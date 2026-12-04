//! VM instructions used by feedback callbacks, including the held operations
//! which must leave their pending store or selected branch on the VM stacks.
use super::control::Held;
use super::dispatch::{admitted, admitted_symbol, dispatch};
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

mod arithmetic;
mod callable;
pub(super) use arithmetic::algebraic_term;
use callable::check_head;
pub(super) use callable::supported_user_attributes;
mod definitions;
pub(in crate::runtime) use definitions::own_value;
pub(super) use definitions::{
    arithmetic_rule, has_own_guards, own_guard, supported_definition, supported_upvalue_target,
    supported_upvalues, user_rule,
};

/// A cheap sufficient fixed-point condition for evaluated data expressions.
/// The completion path otherwise walks large values through the call-stability
/// cache, which inserts one entry per association entry and thrashes its cap.
pub(in crate::runtime::vm) fn stable_data(s: &mut Session, expr: &Expr) -> bool {
    let mut pending = vec![expr];
    while let Some(node) = pending.pop() {
        match node {
            Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::String(_)) => (),
            Expr::Atom(Atom::Symbol(symbol)) => {
                if !s.symbol_is_atom_evaluation_stable(symbol) {
                    return false;
                }
            }
            Expr::Call { head, args } => {
                let Some(name) = expr_as_symbol(head) else {
                    return false;
                };
                if !name.is_system() {
                    return false;
                }
                if s.attribute_set_for_symbol(name)
                    != crate::runtime::default_system_attribute_set(name)
                {
                    return false;
                }
                match name.name() {
                    // Inert data whose parts still evaluate.
                    "List" | "Association" | "Rule" | "Key" => pending.extend(args.iter()),
                    // Held data: the expression itself never rewrites.
                    "RuleDelayed" => (),
                    _ => return false,
                }
            }
        }
    }
    true
}

/// Symbol-free inert data. Its evaluation is a no-op, so an immediate own
/// value can be returned without recompiling and re-executing it on every
/// read; dynamic bindings cannot reach an expression that names no symbol.
pub(in crate::runtime::vm) fn closed_data(s: &Session, expr: &Expr) -> bool {
    let mut pending = vec![expr];
    while let Some(node) = pending.pop() {
        match node {
            Expr::Atom(Atom::Symbol(_)) => return false,
            Expr::Atom(_) => (),
            Expr::Call { head, args } => {
                let Some(name) = expr_as_symbol(head) else {
                    return false;
                };
                if !name.is_system() {
                    return false;
                }
                if s.attribute_set_for_symbol(name)
                    != crate::runtime::default_system_attribute_set(name)
                {
                    return false;
                }
                match name.name() {
                    "List" | "Association" | "Rule" | "Key" => pending.extend(args.iter()),
                    "RuleDelayed" => (),
                    _ => return false,
                }
            }
        }
    }
    true
}

/// Inert-data heads whose evaluation a stable verdict can prove a no-op.
/// Association is excluded: evaluating it canonicalizes entry forms, and a
/// wide literal would insert one call-cache entry per entry and thrash the
/// cap (the completion path's `stable_data` exists for the same reason).
fn inert_data_head(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, .. }
            if matches!(
                expr_as_symbol(head),
                Some(name)
                    if name.is_system()
                        && matches!(name.name(), "List" | "Rule" | "Key" | "RuleDelayed")
            )
    )
}

/// Expressions a scope may deliver itself instead of through a literal frame:
/// its delivery turn rechecks the stability verdict, so only the shape is
/// decided here. Symbols are not included; the scope checks their verdict
/// before hosting so an unstable body keeps the compiled path.
pub(in crate::runtime) fn hostable_literal(expr: &Expr) -> bool {
    crate::runtime::expr_is_self_evaluating_atom(expr) || inert_data_head(expr)
}

#[derive(Clone, Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Op {
    Literal(Held),
    Function(Held),
    FinishCall(Held),
    LiteralFold(Held, usize),
    Prepared(Held),
    UserCall(Symbol, usize),
    Defaults(usize),
    Stack,
    Feedback(Symbol, usize, Option<usize>),
    Primitive(Symbol, usize),
    RuleAtKey(Expr),
    CheckHead,
    PrepareArguments(Held, usize),
    Apply(usize),
    Input(usize),
    ParseReply,
    DispatchPrepared(Symbol, Vec<bool>, bool),
}

impl Op {
    pub(in crate::runtime::vm) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        match self {
            Op::Literal(h)
            | Op::PrepareArguments(h, _)
            | Op::Function(h)
            | Op::LiteralFold(h, _)
            | Op::FinishCall(h)
            | Op::Prepared(h) => visitor.visit_vm_capacity(
                h.parameters.capacity(),
                size_of::<super::bytecode::Parameter>(),
            ),
            Op::DispatchPrepared(_, splice, _) => {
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
    pub(super) fn push_rule_rhs(&mut self, s: &Session, rhs: Expr) -> Result<(), EvalError> {
        let mut code = self
            .program
            .temporary_code(s, rhs, self.values.len(), false)?;
        code.catch_return = true;
        self.frames.push(Frame::Code(code));
        Ok(())
    }

    pub(super) fn push_expression(
        &mut self,
        session: &mut Session,
        expr: Expr,
        top: bool,
    ) -> Result<(), EvalError> {
        // The two instruction-loop turns preserve the push and return boundaries
        // of a literal block, including an externally requested single step.
        // A symbol proven stable at atom evaluation (Null, an unassigned
        // symbol) and inert data the stability cache proves a fixed point
        // (a list of literals) evaluate to themselves, so they need no
        // per-evaluation block; an unstable expression still compiles and
        // resolves through Instruction::Push.
        if !self.program.tracing
            && self.program.profile.is_none()
            && session.current_memory_limit.is_none()
            && (crate::runtime::expr_is_self_evaluating_atom(&expr)
                || matches!(
                    &expr,
                    Expr::Atom(Atom::Symbol(name))
                        if session.symbol_is_atom_evaluation_stable(name)
                )
                || (inert_data_head(&expr) && session.cached_expr_is_evaluation_stable(&expr)))
        {
            self.frames.push(Frame::Literal(Some(expr)));
            return Ok(());
        }
        self.push_expression_compiled(session, expr, top)
    }

    /// Compiles `expr` into a child block without re-running the literal
    /// decision. A caller that has just adjudged the fast path inapplicable
    /// at this instant uses it to avoid a second stability lookup.
    pub(super) fn push_expression_compiled(
        &mut self,
        session: &mut Session,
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
                match admitted_symbol(s, name)? {
                    Ok(_) => {
                        if let Some((each, seed)) = body.and_then(|block| {
                            Each::prepared_fold(block, &operands, self.values.len(), &code.locals)
                        }) {
                            self.values.push(seed);
                            self.frames.push(Frame::Each(each));
                            return Ok(());
                        }
                        let head = Expr::Atom(Atom::Symbol(name));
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
                if !s.symbol_is_atom_evaluation_stable(&name) {
                    if s.vm_loads_stub(&name) || has_own_guards(s, name) {
                        return self.apply_package_stub(s, name, args.into_vec());
                    }
                    if let Some(head) = own_value(s, name)? {
                        return self.apply_named_value(s, name, head, args.into_vec());
                    }
                    super::dispatch::require_stable_symbol(s, &name)?;
                }
                return self.general_call(s, name, args);
            }
            Op::Stack => match admitted(s, "Stack")? {
                Ok(_) => self.guest_stack(s),
                Err(denied) => denied,
            },
            Op::Defaults(n) => {
                let args = user_arguments(take(&mut self.values, base, n)?);
                self.scan_definitions(s, system_expr("Default"), args)?;
                return Ok(());
            }
            Op::Primitive(name, n) => {
                let args = take(&mut self.values, base, n)?;
                if name.is_system_name("Association") {
                    let value = match admitted(s, "Association")? {
                        Ok(_) => return self.association(s, name, args.into()),
                        Err(denied) => denied,
                    };
                    self.values.push(value);
                    return Ok(());
                }
                if matches!(name.name(), "Times" | "Subtract" | "Divide")
                    && s.has_up_value_definitions
                {
                    if let Some(rhs) = arithmetic_rule(s, name.name(), &args)? {
                        return self.push_rule_rhs(s, rhs);
                    }
                }
                if s.attribute_set_for_symbol(&name)
                    .contains(Attribute::Listable)
                    && args
                        .iter()
                        .any(|e| call_items_with_head(e, &system_expr("List")).is_some())
                {
                    if name.is_system_name("Times") {
                        return self.thread_arithmetic(s, name, args);
                    }
                    return Err(error("unsupported listable primitive operands"));
                }
                if matches!(name.name(), "Subtract" | "Divide" | "Min" | "Mod")
                    && !args
                        .iter()
                        .all(|e| matches!(e, Expr::Atom(Atom::Integer(_) | Atom::Rational(_))))
                {
                    return Err(error("unsupported noninteger comparison or arithmetic"));
                }
                if name.is_system_name("Times") && !args.iter().all(algebraic_term) {
                    return Err(error("unsupported multiplicative operands"));
                }
                // Exact integral powers use the bounded native arithmetic handler.
                if name.is_system_name("Power")
                    && !matches!(
                        args.as_slice(),
                        [
                            base,
                            Expr::Atom(Atom::Integer(_))
                        ] if algebraic_term(base)
                    )
                {
                    return Err(error("unsupported Power operands"));
                }
                dispatch(s, name, args.into())?
            }
            Op::Apply(n) => {
                let args = take(&mut self.values, base, n)?;
                let function = pop(&mut self.values, base)?;
                return self.apply_head(s, function, args);
            }
            Op::PrepareArguments(source, end) => {
                let head = self
                    .values
                    .last()
                    .ok_or_else(|| error("missing call head"))?;
                check_head(s, head)?;
                let attrs = s.call_preparation_metadata(head).attributes();
                if attrs.hold_attribute() != crate::runtime::HoldAttribute::None
                    || attrs.sequence_hold()
                {
                    let Expr::Call { args, .. } = source.instantiate(&code.locals) else {
                        return Err(error("invalid application source"));
                    };
                    let head = pop(&mut self.values, base)?;
                    let Some(Frame::Code(code)) = self.frames.last_mut() else {
                        return Err(error("missing application caller"));
                    };
                    code.pc = end;
                    self.frames.push(Frame::Prepared(Box::new(
                        super::prepared::Prepared::application(
                            head,
                            args,
                            attrs,
                            self.values.len(),
                        ),
                    )));
                }
                return Ok(());
            }
            Op::CheckHead => {
                let head = self
                    .values
                    .last()
                    .ok_or_else(|| error("missing callable head"))?;
                return check_head(s, head);
            }
            Op::Input(n) => {
                let args = take(&mut self.values, base, n)?;
                match admitted(s, "Input")? {
                    Ok(_) => s.vm_input_text(&args)?,
                    Err(denied) => denied,
                }
            }
            Op::RuleAtKey(key) => {
                Expr::call(system_expr("Rule"), vec![key, pop(&mut self.values, base)?])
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
            Op::DispatchPrepared(name, splice, ordinary) => {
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
                if s.vm_unregistered_head(&name) {
                    return self.general_call(s, name, args);
                }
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
                            | "LazyList"
                            | "Style"
                            | "UpTo"
                            | "File"
                    )
                {
                    self.values
                        .push(Expr::call_with_shared_args(system_expr(name.name()), args));
                    return Ok(());
                }
                match admitted_symbol(s, name)? {
                    Err(denied) => denied,
                    Ok(_)
                        if super::comparison::FAMILY.contains(&name.name())
                            || super::lazy::needs_cursor(name.name()) =>
                    {
                        self.frames.push(Frame::Library(Box::new(
                            super::reconstruct::library::LibraryCall::new(
                                name,
                                args,
                                self.values.len(),
                            ),
                        )));
                        return Ok(());
                    }
                    Ok(_) if name.is_system_name("Association") => {
                        return self.association(s, name, args);
                    }
                    Ok(handler) if super::catalog::NATIVE.contains(&name.name()) => {
                        let head = Expr::Atom(Atom::Symbol(name));
                        let attrs = s.attribute_set_for_symbol(&name);
                        match s.dispatch_listable_stage(&head, &args, attrs)? {
                            crate::runtime::ThreadingDispatch::Threaded(call) => {
                                return self.push_expression(s, call, false);
                            }
                            crate::runtime::ThreadingDispatch::Mismatch => {
                                Expr::call_with_shared_args(head, args)
                            }
                            crate::runtime::ThreadingDispatch::NotApplicable => {
                                s.run_builtin_handler(handler, &head, &args)?
                            }
                        }
                    }
                    Ok(handler) if super::lazy::admits(name.name()) => {
                        s.run_builtin_handler(handler, &system_expr(name.name()), &args)?
                    }
                    Ok(_)
                        if name.is_system_name("Inner")
                            || super::catalog::CURSORS.contains(&name.name()) =>
                    {
                        self.frames.push(Frame::Feedback(Box::new(Feedback {
                            name,
                            args,
                            cursor: Cursor::Start,
                            awaiting_answer: false,
                            base: self.values.len(),
                        })));
                        return Ok(());
                    }
                    Ok(_) if super::reconstruct::FAMILY.contains(&name.name()) => {
                        self.frames.push(Frame::Reconstruct(Box::new(
                            super::reconstruct::Reconstruction::new(name, args, self.values.len()),
                        )));
                        return Ok(());
                    }
                    Ok(_) if name.is_system_name("If") => {
                        if !(2..=4).contains(&args.len()) {
                            s.invalid_call_with_arg_range("If", &args, 2, 4)
                        } else {
                            let code = self.program.prepared_if(s, args, self.values.len())?;
                            self.frames.push(Frame::Code(code));
                            return Ok(());
                        }
                    }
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
impl Machine {
    fn association(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
    ) -> Result<(), EvalError> {
        let items = match args.as_ref() {
            [one] => call_items_with_head(one, &system_expr("List")).unwrap_or(&args),
            many => many,
        };
        let Some(entries) = crate::runtime::parse_association_entry_forms_deep(items) else {
            self.values.push(Expr::call_with_shared_args(
                system_expr("Association"),
                args,
            ));
            return Ok(());
        };
        if entries
            .iter()
            .all(|e| s.cached_expr_is_evaluation_stable(&e.key))
        {
            self.values
                .push(crate::runtime::render_association_entry_forms_preserving_heads(entries));
        } else {
            self.frames.push(Frame::Feedback(Box::new(Feedback {
                name,
                args,
                base: self.values.len(),
                cursor: Cursor::Start,
                awaiting_answer: false,
            })));
        }
        Ok(())
    }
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
