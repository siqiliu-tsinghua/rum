//! Grouping and nested merging share a depth-first stack. A parent retains
//! its ordered keys until every child has supplied its value.
use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Entry {
    form: Option<(Expr, bool)>,
    value: Expr,
}

#[derive(FrameRootTrace)]
struct Bucket {
    depth: usize,
    association: bool,
    remaining: Vec<Entry>,
    groups: IndexedGroups<Entry>,
}

#[derive(FrameRootTrace)]
enum Task {
    Group(Bucket),
    Key(Bucket, Entry),
    Value(Bucket, Entry, Expr),
    Merge(Vec<(Expr, Vec<Expr>)>),
    Combine(Expr),
    Build(Vec<Expr>),
    Answer,
}

#[derive(FrameRootTrace)]
struct Tree {
    specs: Vec<GroupBySpec>,
    reducer: Option<Expr>,
    work: Vec<Task>,
    values: Vec<Expr>,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    if let [f] = args.as_ref() {
        return Ok(Next::Done(keyed_operator_form_slot_first(n, f.clone())));
    }
    let mut tree = Tree {
        specs: Vec::new(),
        reducer: None,
        work: Vec::new(),
        values: Vec::new(),
    };
    if n == "MergeNested" {
        let [data, f] = args.as_ref() else {
            return Ok(Next::Done(Expr::call_with_shared_args(
                system_expr(n),
                args.clone(),
            )));
        };
        let Some(collections) = list_items(data).and_then(|items| {
            items
                .iter()
                .map(association_entries_from_expr)
                .collect::<Option<Vec<_>>>()
        }) else {
            return Ok(Next::Done(Expr::call_with_shared_args(
                system_expr(n),
                args.clone(),
            )));
        };
        tree.reducer = Some(f.clone());
        tree.work.push(Task::Merge(
            IndexedGroups::collect(collections.into_iter().flatten()).into_entries(),
        ));
    } else {
        let [data, spec, ..] = args.as_ref() else {
            return Ok(Next::Done(s.invalid_call_with_message(
                n,
                &args,
                "argb",
                between_one_and_three_argument_count_message(n, args.len()),
            )));
        };
        if args.len() > 3 {
            return Ok(Next::Done(s.invalid_call_with_message(
                n,
                &args,
                "argb",
                between_one_and_three_argument_count_message(n, args.len()),
            )));
        }
        tree.reducer = args.get(2).cloned();
        tree.specs = group_by_specs(spec);
        let (association, items) = if let Some(entries) = association_entry_forms_from_expr(data) {
            (
                true,
                entries
                    .into_iter()
                    .map(|e| Entry {
                        form: Some((e.key, e.delayed)),
                        value: e.value,
                    })
                    .collect(),
            )
        } else if let Some(items) = list_items(data) {
            (
                false,
                items
                    .iter()
                    .map(|e| Entry {
                        form: None,
                        value: e.clone(),
                    })
                    .collect(),
            )
        } else {
            return Ok(Next::Done(s.invalid_call_with_message(
                n,
                &args,
                "list1",
                invalid_keyed_collection_list_message(data),
            )));
        };
        tree.group(0, association, items)?;
    }
    Ok(Next::Run(Box::new(tree)))
}

fn invalid() -> EvalError {
    EvalError::VmError("invalid grouping cursor".into())
}

impl Tree {
    fn group(
        &mut self,
        depth: usize,
        association: bool,
        mut entries: Vec<Entry>,
    ) -> Result<(), EvalError> {
        if depth == self.specs.len() {
            if entries.is_empty() && self.reducer.is_some() {
                self.values.push(render_association(Vec::new()));
                return Ok(());
            }
            let value = if association {
                let forms = entries
                    .into_iter()
                    .map(|e| {
                        let (key, delayed) = e.form.ok_or_else(invalid)?;
                        Ok(AssociationEntryForm {
                            key,
                            value: e.value,
                            delayed,
                        })
                    })
                    .collect::<Result<_, EvalError>>()?;
                render_association_entry_forms_preserving_heads(forms)
            } else {
                Expr::call(
                    system_expr("List"),
                    entries.into_iter().map(|e| e.value).collect(),
                )
            };
            self.work.push(Task::Combine(value));
        } else {
            entries.reverse();
            self.work.push(Task::Group(Bucket {
                depth,
                association,
                remaining: entries,
                groups: IndexedGroups::from_entries(Vec::new()),
            }));
        }
        Ok(())
    }
}

impl Cursor for Tree {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        let Some(task) = self.work.pop() else {
            if self.values.len() != 1 {
                return Err(invalid());
            }
            return self.values.pop().map(Next::Done).ok_or_else(invalid);
        };
        match task {
            Task::Group(mut b) => {
                if let Some(item) = b.remaining.pop() {
                    let expr = Expr::call(
                        self.specs[b.depth].key_function.clone(),
                        vec![item.value.clone()],
                    );
                    self.work.push(Task::Key(b, item));
                    return Ok(Next::Call(expr, self));
                }
                let (keys, groups): (Vec<_>, Vec<_>) = b.groups.into_entries().into_iter().unzip();
                self.work.push(Task::Build(keys));
                for items in groups.into_iter().rev() {
                    self.group(b.depth + 1, b.association, items)?;
                }
            }
            Task::Key(mut b, item) => {
                let key = answer.ok_or_else(invalid)?;
                if let Some(f) = &self.specs[b.depth].value_function {
                    let call = Expr::call(f.clone(), vec![item.value.clone()]);
                    self.work.push(Task::Value(b, item, key));
                    return Ok(Next::Call(call, self));
                }
                b.groups.push(key, item);
                self.work.push(Task::Group(b));
            }
            Task::Value(mut b, mut item, key) => {
                item.value = answer.ok_or_else(invalid)?;
                b.groups.push(key, item);
                self.work.push(Task::Group(b));
            }
            Task::Combine(value) => {
                if let Some(f) = &self.reducer {
                    let call = Expr::call(f.clone(), vec![value]);
                    self.work.push(Task::Answer);
                    return Ok(Next::Call(call, self));
                }
                self.values.push(value);
            }
            Task::Merge(groups) => {
                let (keys, groups): (Vec<_>, Vec<_>) = groups.into_iter().unzip();
                self.work.push(Task::Build(keys));
                for items in groups.into_iter().rev() {
                    if let Some(nested) = items
                        .iter()
                        .map(association_entries_from_expr)
                        .collect::<Option<Vec<_>>>()
                    {
                        self.work.push(Task::Merge(
                            IndexedGroups::collect(nested.into_iter().flatten()).into_entries(),
                        ));
                    } else {
                        self.work
                            .push(Task::Combine(Expr::call(system_expr("List"), items)));
                    }
                }
            }
            Task::Answer => self.values.push(answer.ok_or_else(invalid)?),
            Task::Build(keys) => {
                let base = self
                    .values
                    .len()
                    .checked_sub(keys.len())
                    .ok_or_else(invalid)?;
                let entries = keys.into_iter().zip(self.values.drain(base..)).collect();
                self.values.push(render_association(entries));
            }
        }
        Ok(Next::Run(self))
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.work.capacity(), size_of::<Task>());
        v.visit_vm_capacity(self.specs.capacity(), size_of::<GroupBySpec>());
        v.visit_vm_capacity(self.values.capacity(), size_of::<Expr>());
        for t in &self.work {
            match t {
                Task::Group(b) | Task::Key(b, _) | Task::Value(b, _, _) => {
                    v.visit_vm_capacity(b.remaining.capacity(), size_of::<Entry>());
                    v.visit_vm_capacity(
                        b.groups.entries.capacity(),
                        size_of::<(Expr, Vec<Entry>)>(),
                    );
                    for (_, items) in &b.groups.entries {
                        v.visit_vm_capacity(items.capacity(), size_of::<Entry>());
                    }
                    if let Some(p) = &b.groups.positions {
                        v.visit_vm_capacity(p.capacity(), size_of::<(Expr, usize)>());
                    }
                }
                Task::Merge(g) => {
                    v.visit_vm_capacity(g.capacity(), size_of::<(Expr, Vec<Expr>)>());
                    for (_, items) in g {
                        v.visit_vm_capacity(items.capacity(), size_of::<Expr>());
                    }
                }
                Task::Build(k) => v.visit_vm_capacity(k.capacity(), size_of::<Expr>()),
                _ => (),
            }
        }
    }
}
