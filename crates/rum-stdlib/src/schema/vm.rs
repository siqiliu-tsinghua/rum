//! Each container retains the destination of its unfinished child. A guest
//! return completes one leaf or starts validation of a default value.
use super::association::{enter_association, finish_association, next_association};
use super::format::{
    error_at_path, finish_abort, finish_leaf, pending_path, prefix_entry_abort,
    prefix_entry_errors, push_error, render,
};
use super::state::{
    ListWork, LiveSchemaContainer as Container, SchemaAbort, SchemaDestination as Destination,
};
use super::*;
use rum_core::Symbol;
use rum_runtime::kernel_api::{
    is_system_symbol_name, system_expr,
    vm_reconstruct::library::{self, Cursor, Next},
};

#[derive(FrameRootTrace)]
enum Schema {
    Value(Symbol, SharedArgs),
    Child(SchemaState, Await),
}

#[derive(FrameRootTrace)]
enum Await {
    Walk,
    Leaf(Expr, Expr),
    Default(Expr),
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    match args.as_ref() {
        [] => begin(s, name, None, &[]),
        [_] => Ok(Next::Done(Expr::call_with_shared_args(
            system_expr(name.name()),
            args,
        ))),
        [value, ..] => Ok(Next::Call(
            value.clone(),
            Box::new(Schema::Value(name, args)),
        )),
    }
}

fn begin(s: &mut Session, name: Symbol, value: Option<&Expr>, tail: &[Expr]) -> library::Result {
    let (value, schema, options) = match parse_schema_call(name.name(), value, tail) {
        Ok(parsed) => parsed,
        Err(message) => return Ok(Next::Done(fail_schema(s, name.name(), message))),
    };
    let mode = if name.is_system_name("ConformSchema") {
        SchemaMode::Conform
    } else {
        SchemaMode::Errors
    };
    let state = SchemaState {
        mode,
        options,
        stack: Vec::new(),
        path: SchemaPath::root(),
        errors: Vec::new(),
    };
    drive(
        s,
        state,
        SchemaTask::Visit {
            value: value.clone(),
            schema: schema.clone(),
        },
    )
}

fn unexpected() -> EvalError {
    EvalError::VmError("invalid schema return slot".into())
}

impl Cursor for Schema {
    fn advance(self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        match *self {
            Self::Value(name, args) => {
                begin(s, name, Some(&answer.ok_or_else(unexpected)?), &args[1..])
            }
            Self::Child(mut state, awaiting) => {
                let task = match awaiting {
                    Await::Walk => SchemaTask::Next,
                    Await::Leaf(value, schema) => {
                        finish_leaf(&mut state, &value, &schema, &answer.ok_or_else(unexpected)?);
                        SchemaTask::ChildDone { value }
                    }
                    Await::Default(schema) => SchemaTask::Visit {
                        value: answer.ok_or_else(unexpected)?,
                        schema,
                    },
                };
                drive(s, state, task)
            }
        }
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        let Self::Child(st, _) = self else {
            return;
        };
        v.visit_vm_capacity(st.stack.capacity(), size_of::<Container>());
        v.visit_vm_capacity(st.path.rendered.capacity(), 1);
        v.visit_vm_capacity(st.errors.capacity(), size_of::<state::SchemaError>());
        for e in &st.errors {
            v.visit_vm_capacity(e.path.capacity() + e.message.capacity(), 1);
        }
        for c in &st.stack {
            match c {
                Container::List(w) => v.visit_vm_capacity(w.output.capacity(), size_of::<Expr>()),
                Container::Association(w) => {
                    v.visit_vm_capacity(
                        w.schema_entries.capacity(),
                        size_of::<state::SchemaEntry>(),
                    );
                    for e in &w.schema_entries {
                        v.visit_vm_capacity(e.key.capacity(), 1);
                    }
                    v.visit_vm_capacity(
                        w.value_entries.capacity() + w.default_entries.capacity(),
                        size_of::<(Expr, Expr)>(),
                    );
                    v.visit_vm_capacity(w.matched.capacity(), size_of::<bool>());
                    v.visit_vm_capacity(w.conformed_by_index.capacity(), size_of::<Option<Expr>>());
                    if let Some(p) = &w.positions {
                        v.visit_vm_capacity(p.capacity(), size_of::<usize>());
                    }
                    if let Some(Destination::DefaultEntry { key }) = &w.waiting {
                        v.visit_vm_capacity(key.capacity(), 1);
                    }
                }
            }
        }
    }
}

fn drive(s: &mut Session, mut st: SchemaState, mut task: SchemaTask) -> library::Result {
    let mode = st.mode;
    loop {
        task = match task {
            SchemaTask::Visit { value, schema } => match &schema {
                Expr::Call { head, .. } if is_system_symbol_name(head, "Association") => {
                    match enter_association(&mut st, &value, &schema) {
                        Ok(Some(w)) => {
                            st.stack.push(Container::Association(w));
                            SchemaTask::Next
                        }
                        Ok(None) => SchemaTask::ChildDone { value },
                        Err(e) => return finish_abort(s, mode.symbol(), e).map(Next::Done),
                    }
                }
                Expr::Call { head, .. } if is_system_symbol_name(head, "List") => {
                    let schema = match parse::parse_list_schema(&schema, &st.path) {
                        Ok(schema) => schema,
                        Err(e) => {
                            return finish_abort(
                                s,
                                mode.symbol(),
                                error_at_path(e, pending_path(&st.stack)),
                            )
                            .map(Next::Done);
                        }
                    };
                    if let Expr::Call { head, args } = &value {
                        if is_system_symbol_name(head, "List") {
                            st.stack.push(Container::List(ListWork {
                                items: args.clone(),
                                item_schema: schema.clone(),
                                next: 0,
                                output: Vec::with_capacity(args.len()),
                                path_len: st.path.rendered.len(),
                                waiting: None,
                            }));
                            return Ok(Next::Run(Box::new(Schema::Child(st, Await::Walk))));
                        }
                    }
                    push_error(
                        &mut st.errors,
                        &pending_path(&st.stack),
                        format!("expected List, got {}", render(&value)),
                    );
                    SchemaTask::ChildDone { value }
                }
                _ => {
                    return Ok(Next::Call(
                        Expr::call(system_expr("MatchQ"), vec![value.clone(), schema.clone()]),
                        Box::new(Schema::Child(st, Await::Leaf(value, schema))),
                    ));
                }
            },
            SchemaTask::Default { value, schema } => {
                return Ok(Next::Call(
                    value,
                    Box::new(Schema::Child(st, Await::Default(schema))),
                ));
            }
            SchemaTask::ChildDone { value } => {
                let Some(c) = st.stack.last_mut() else {
                    return finish_validation(s, st, value).map(Next::Done);
                };
                let len = match c {
                    Container::List(w) => {
                        if !matches!(w.waiting.take(), Some(Destination::ListItem)) {
                            return Err(unexpected());
                        }
                        w.output.push(value);
                        w.path_len
                    }
                    Container::Association(w) => {
                        match w.waiting.take() {
                            Some(Destination::ExistingEntry { index }) => {
                                w.conformed_by_index[index] = Some(value)
                            }
                            Some(Destination::DefaultEntry { key }) => {
                                w.default_entries.push((Expr::string(key), value))
                            }
                            _ => return Err(unexpected()),
                        }
                        w.path_len
                    }
                };
                st.path.truncate(len);
                return Ok(Next::Run(Box::new(Schema::Child(st, Await::Walk))));
            }
            SchemaTask::Next => match next(&mut st)? {
                Ok(task) => task,
                Err(abort) => return finish_abort(s, mode.symbol(), abort).map(Next::Done),
            },
        };
    }
}

fn next(st: &mut SchemaState) -> Result<Result<SchemaTask, SchemaAbort>, EvalError> {
    let old = st.errors.len();
    let (top, parents) = st.stack.split_last_mut().ok_or_else(unexpected)?;
    match top {
        Container::List(w) => {
            if let Some(value) = w.items.get(w.next).cloned() {
                w.next += 1;
                w.waiting = Some(Destination::ListItem);
                return Ok(Ok(SchemaTask::Visit {
                    value,
                    schema: w.item_schema.clone(),
                }));
            }
        }
        Container::Association(w) => {
            let next = next_association(w, &mut st.path, &mut st.errors);
            prefix_entry_errors(&mut st.errors[old..], parents);
            match next {
                Ok(Some(t)) => return Ok(Ok(t)),
                Err(e) => return Ok(Err(prefix_entry_abort(e, parents))),
                Ok(None) => (),
            }
        }
    }
    let old = st.errors.len();
    let value = match st.stack.pop().ok_or_else(unexpected)? {
        Container::List(w) => Expr::call(system_expr("List"), w.output),
        Container::Association(w) => {
            finish_association(w, st.options, &mut st.path, &mut st.errors)
        }
    };
    prefix_entry_errors(&mut st.errors[old..], &st.stack);
    Ok(Ok(SchemaTask::ChildDone { value }))
}
