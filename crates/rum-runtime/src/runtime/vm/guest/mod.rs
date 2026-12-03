//! VM instructions used by feedback callbacks, including the held operations
//! which must leave their pending store or selected branch on the VM stacks.
use super::control::Held;
use super::dispatch::{admitted, dispatch};
use super::error;
use super::feedback::{Cursor, Feedback};
use super::frames::{Code, Each, Frame};
use super::machine::{Machine, pop, take};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    Attribute, EvalError, FunctionSpec, Session, call_items_with_head, expr_as_symbol,
    is_system_symbol_name, parse_function, substitute_lexical_bindings, substitute_slots,
    system_expr,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};
use std::collections::BTreeSet;

mod definitions;
pub(super) use definitions::{
    arithmetic_rule, own_value, supported_definition, supported_upvalue_target, supported_upvalues,
    user_rule,
};

#[derive(Clone, Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Op {
    Literal(Held),
    Function(Held),
    FinishCall(Held),
    LiteralFold(Held, usize),
    Prepared(Held),
    UserCall(Symbol, usize),
    Feedback(Symbol, usize, Option<usize>),
    Primitive(Symbol, usize),
    Apply(usize),
    Input(usize),
    ParseReply,
    Switch(Held, bool),
    Scope(Symbol, Vec<bool>, bool),
}

impl Op {
    pub(in crate::runtime::vm) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        match self {
            Op::Literal(h)
            | Op::Function(h)
            | Op::LiteralFold(h, _)
            | Op::FinishCall(h)
            | Op::Switch(h, _)
            | Op::Prepared(h) => visitor.visit_vm_capacity(
                h.parameters.capacity(),
                size_of::<super::bytecode::Parameter>(),
            ),
            Op::Scope(_, splice, _) => {
                visitor.visit_vm_capacity(splice.capacity(), size_of::<bool>())
            }
            _ => (),
        }
    }
}

impl super::bytecode::Program {
    pub(super) fn temporary_code(
        &mut self,
        session: &Session,
        expr: Expr,
        base: usize,
        top: bool,
    ) -> Result<Code, EvalError> {
        let checkpoint = (self.blocks.len(), self.definitions.len());
        let block = self.block(session, &expr, &[], top)?;
        let source = self.tracing.then_some(expr);
        self.temporaries.push((block, checkpoint.0, checkpoint.1));
        Ok(Code::new(block, base, Vec::new(), source))
    }
}

impl Machine {
    pub(super) fn push_expression(
        &mut self,
        session: &Session,
        expr: Expr,
        top: bool,
    ) -> Result<(), EvalError> {
        let code = self
            .program
            .temporary_code(session, expr, self.values.len(), top)?;
        self.frames.push(Frame::Code(code));
        Ok(())
    }

    pub(super) fn execute_guest(&mut self, s: &mut Session, op: Op) -> Result<(), EvalError> {
        let Some(Frame::Code(code)) = self.frames.last() else {
            return Err(error("missing guest instruction caller"));
        };
        let base = code.base;
        let value = match op {
            Op::Literal(h) => h.instantiate(&code.locals),
            Op::Function(h) => match admitted(s, "Function")? {
                Ok(_) => h.instantiate(&code.locals),
                Err(denied) => denied,
            },
            Op::LiteralFold(template, body) => {
                let Expr::Call { args, .. } = template.instantiate(&code.locals) else {
                    return Err(error("invalid compiled Fold"));
                };
                let function = admitted(s, "Function")?;
                match admitted(s, "Fold")? {
                    Ok(_) => {
                        if let Err(denied) = function {
                            let mut operands = args.to_vec();
                            operands[0] = denied;
                            self.frames.push(Frame::Feedback(Box::new(Feedback {
                                name: Symbol::system("Fold"),
                                args: operands.into(),
                                cursor: Cursor::Start,
                                awaiting_answer: false,
                                base: self.values.len(),
                            })));
                        } else {
                            let (each, seed) =
                                Each::prepared_fold(body, &args, self.values.len(), &code.locals)
                                    .ok_or_else(|| error("invalid compiled Fold operands"))?;
                            self.values.push(seed);
                            self.frames.push(Frame::Each(each));
                        }
                        return Ok(());
                    }
                    Err(denied) => denied,
                }
            }
            Op::Feedback(name, n, body) => {
                let operands = take(&mut self.values, base, n)?;
                match admitted(s, name.name())? {
                    Ok(_) => {
                        if let Some((each, seed)) = body.and_then(|block| {
                            Each::prepared_fold(block, &operands, self.values.len(), &code.locals)
                        }) {
                            self.values.push(seed);
                            self.frames.push(Frame::Each(each));
                            return Ok(());
                        }
                        let head = system_expr(name.name());
                        let attrs = s.attribute_set_for_symbol(&name);
                        let mut prepared = Vec::with_capacity(operands.len());
                        for operand in operands {
                            crate::runtime::append_prepared_argument(
                                &mut prepared,
                                operand,
                                true,
                                attrs.sequence_hold(),
                            );
                        }
                        let args = s.normalize_call_args_shared(&head, prepared.into(), attrs);
                        self.frames.push(Frame::Feedback(Box::new(Feedback {
                            name,
                            args,
                            cursor: Cursor::Start,
                            awaiting_answer: false,
                            base: self.values.len(),
                        })));
                        return Ok(());
                    }
                    Err(denied) => denied,
                }
            }
            Op::FinishCall(template) => {
                let result = pop(&mut self.values, base)?;
                let before = template.instantiate(&code.locals);
                return self.finish_call(s, &before, result);
            }
            Op::Prepared(template) => {
                let call = template.instantiate(&code.locals);
                return self.prepared_call(s, call);
            }
            Op::UserCall(name, n) => {
                let args = user_arguments(take(&mut self.values, base, n)?);
                return self.general_call(s, name, args);
            }
            Op::Primitive(name, n) => {
                let args = take(&mut self.values, base, n)?;
                if name.is_system_name("Association") {
                    let value = match admitted(s, "Association")? {
                        Ok(_) => association(s, args)?,
                        Err(denied) => denied,
                    };
                    self.values.push(value);
                    return Ok(());
                }
                if matches!(name.name(), "Times" | "Subtract" | "Divide")
                    && s.has_up_value_definitions
                {
                    if let Some(rhs) = arithmetic_rule(s, name.name(), &args)? {
                        return self.push_expression(s, rhs, false);
                    }
                }
                if s.attribute_set_for_symbol(&name)
                    .contains(Attribute::Listable)
                    && args
                        .iter()
                        .any(|e| call_items_with_head(e, &system_expr("List")).is_some())
                {
                    return Err(error("unsupported listable primitive operands"));
                }
                if matches!(
                    name.name(),
                    "Times" | "Subtract" | "Divide" | "Min" | "Less"
                ) && !args
                    .iter()
                    .all(|e| matches!(e, Expr::Atom(Atom::Integer(_) | Atom::Rational(_))))
                {
                    return Err(error("unsupported noninteger comparison or arithmetic"));
                }
                if name.is_system_name("Part")
                    && !matches!(args.as_slice(), [Expr::Call {head,..}, selectors @ ..]
                    if is_system_symbol_name(head,"List") && selectors.iter().all(|e| matches!(e,Expr::Atom(Atom::Integer(_)))))
                {
                    return Err(error("unsupported Part read"));
                }
                dispatch(s, name.name(), args.into())?
            }
            Op::Apply(n) => {
                let args = take(&mut self.values, base, n)?;
                let function = pop(&mut self.values, base)?;
                if let Some(value) = s.apply_association_to_args(&function, &args) {
                    self.values.push(value);
                    return Ok(());
                }
                let body = match parse_function(&function)
                    .ok_or_else(|| error("unsupported computed head"))?
                {
                    FunctionSpec::SlotBased { body, .. } => substitute_slots(body, &args),
                    FunctionSpec::Explicit { params, body, .. } => {
                        if params.len() > args.len() {
                            s.push_message(
                                "Function",
                                "argx",
                                format!(
                                    "expected at least {} argument(s), got {}",
                                    params.len(),
                                    args.len()
                                ),
                            );
                            self.values.push(Expr::call(function, args));
                            return Ok(());
                        }
                        let bindings = params.into_iter().zip(args).collect();
                        substitute_lexical_bindings(body, &bindings, &BTreeSet::new())
                    }
                };
                return self.push_expression(s, body, false);
            }
            Op::Input(n) => {
                let args = take(&mut self.values, base, n)?;
                match admitted(s, "Input")? {
                    Ok(_) => s.vm_input_text(&args)?,
                    Err(denied) => denied,
                }
            }
            Op::ParseReply => {
                let value = pop(&mut self.values, base)?;
                if let Expr::Atom(Atom::String(source)) = value {
                    let expr = s
                        .lower_text(&source)
                        .map_err(|e| e.with_input_source(source))?;
                    return self.push_expression(s, expr, true);
                }
                value
            }
            Op::Switch(h, top) => {
                let source = h.instantiate(&code.locals);
                let subject = pop(&mut self.values, base)?;
                match admitted(s, "Switch")? {
                    Ok(_) => {
                        let Expr::Call { head, args } = source else {
                            return Err(error("invalid Switch template"));
                        };
                        for pair in args[1..].chunks_exact(2) {
                            let hit = match &pair[0] {
                                Expr::Atom(Atom::Integer(_) | Atom::String(_)) => {
                                    pair[0] == subject
                                }
                                p if matches!(
                                    call_items_with_head(p, &system_expr("Blank")),
                                    Some([])
                                ) =>
                                {
                                    true
                                }
                                _ => return Err(error("unsupported Switch pattern")),
                            };
                            if hit {
                                return self.push_expression(s, pair[1].clone(), top);
                            }
                        }
                        let mut args = args.to_vec();
                        args[0] = subject;
                        Expr::call(head.as_ref().clone(), args)
                    }
                    Err(denied) => denied,
                }
            }
            Op::Scope(name, splice, ordinary) => {
                let args = take(&mut self.values, base, splice.len())?;
                let args = if ordinary {
                    let attrs = s.attribute_set_for_symbol(&name);
                    let mut prepared = Vec::with_capacity(args.len());
                    for (arg, splice) in args.into_iter().zip(splice) {
                        crate::runtime::append_prepared_argument(
                            &mut prepared,
                            arg,
                            splice,
                            attrs.sequence_hold(),
                        );
                    }
                    s.normalize_call_args_shared(&system_expr(name.name()), prepared.into(), attrs)
                } else {
                    args.into()
                };
                if s.builtin_dispatch_spec_for_symbol(&name)
                    .is_none_or(|spec| spec.handler.is_none())
                    && matches!(
                        name.name(),
                        "Blank"
                            | "Pattern"
                            | "PatternTest"
                            | "Condition"
                            | "Exception"
                            | "OptionsPattern"
                            | "Hold"
                            | "HoldComplete"
                    )
                {
                    self.values
                        .push(Expr::call_with_shared_args(system_expr(name.name()), args));
                    return Ok(());
                }
                match admitted(s, name.name())? {
                    Err(denied) => denied,
                    Ok(handler) => {
                        let step = super::scope::start(s, name, args, handler)?;
                        return self.scope_step(s, step);
                    }
                }
            }
        };
        self.values.push(value);
        Ok(())
    }

    pub(in crate::runtime::vm) fn finish_call(
        &mut self,
        s: &mut Session,
        before: &Expr,
        result: Expr,
    ) -> Result<(), EvalError> {
        if before != &result {
            if self.program.tracing {
                super::trace::pass(s, before, &result);
            }
            if !s.cached_expr_is_evaluation_stable(&result) {
                return self.push_expression(s, result, false);
            }
        }
        self.values.push(result);
        Ok(())
    }
}

/// Closed association keys need only the same data canonicalization as the
/// native handler. A key changed by a later argument needs a guest revisit.
fn association(s: &mut Session, args: Vec<Expr>) -> Result<Expr, EvalError> {
    let items = match args.as_slice() {
        [one] => call_items_with_head(one, &system_expr("List")).unwrap_or(&args),
        many => many,
    };
    let Some(entries) = crate::runtime::parse_association_entry_forms_deep(items) else {
        return Ok(Expr::call(system_expr("Association"), args));
    };
    if entries
        .iter()
        .any(|entry| !s.cached_expr_is_evaluation_stable(&entry.key))
    {
        return Err(error("unsupported association key requiring reevaluation"));
    }
    Ok(crate::runtime::render_association_entry_forms_preserving_heads(entries))
}

pub(super) fn list_arguments(args: Vec<Expr>) -> Vec<Expr> {
    let mut prepared = Vec::with_capacity(args.len());
    for arg in args {
        crate::runtime::append_prepared_list_argument(&mut prepared, arg, true, false);
    }
    prepared
}

pub(super) fn user_arguments(args: Vec<Expr>) -> SharedArgs {
    let mut prepared = Vec::with_capacity(args.len());
    for value in args {
        crate::runtime::append_prepared_argument(&mut prepared, value, true, false);
    }
    prepared.into()
}
