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
    Attribute, BuiltinFn, EvalError, FunctionSpec, Session, call_items_with_head, expr_as_symbol,
    is_system_symbol_name, parse_function, substitute_lexical_bindings, substitute_slots,
    system_expr,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};
use std::collections::BTreeSet;

mod arithmetic;
mod callable;
mod operand15;
mod rules15;
pub(super) use arithmetic::algebraic_term;
pub(super) use callable::check_head;
pub(super) use callable::supported_user_attributes;
pub(super) use operand15::{take_user_operand, unobserved};
mod definitions;
pub(in crate::runtime) use definitions::own_value;
pub(super) use definitions::{
    arithmetic_rule, has_own_guards, own_guard, supported_definition, supported_upvalue_target,
    supported_upvalues, upvalue, user_rule,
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

#[derive(Debug, rum_derive::FrameRootTrace)]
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

impl Machine {
    pub(super) fn push_rule_rhs(&mut self, s: &Session, rhs: Expr) -> Result<(), EvalError> {
        let mut code = self
            .program
            .temporary_code(s, rhs, self.values.len(), false, None)?;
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
        self.push_operand(session, expr, top)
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
        #[cfg(test)]
        let watch = self.frames.last().and_then(|frame| match frame {
            Frame::Scope(scope) => match scope.phase {
                super::scope::Phase::ObservedFunction(key) => Some((key, expr.clone())),
                _ => None,
            },
            _ => None,
        });
        let code = self
            .program
            .temporary_code(session, expr, self.values.len(), top, None)?;
        #[cfg(test)]
        if let Some((key, body)) = watch {
            self.program.blocks[code.block].body_listener = session.vm_compiled_key(key, &body);
        }
        self.frames.push(Frame::Code(code));
        Ok(())
    }

    pub(super) fn user_call(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
    ) -> Result<(), EvalError> {
        if !s.symbol_is_atom_evaluation_stable(&name) {
            if s.vm_loads_stub(&name) || has_own_guards(s, name) {
                return self.apply_package_stub(s, name, args.into_vec());
            }
            if let Some(head) = own_value(s, name)? {
                return self.apply_named_value(s, name, head, args.into_vec());
            }
            super::dispatch::require_inert_tag(s, &name)?;
        }
        self.general_call(s, name, args)
    }

    pub(super) fn primitive(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
    ) -> Result<(), EvalError> {
        if name.is_system_name("Association") {
            let value = match admit_system_name(s, name)? {
                Ok(_) => return self.association(s, name, args.into()),
                Err(denied) => denied,
            };
            self.values.push(value);
            return Ok(());
        }
        if matches!(name.name(), "Times" | "Subtract" | "Divide") && s.has_up_value_definitions {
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
        self.values.push(dispatch(s, name, args.into())?);
        Ok(())
    }

    pub(super) fn parse_reply(&mut self, s: &mut Session, value: Expr) -> Result<(), EvalError> {
        if let Expr::Atom(Atom::String(source)) = value {
            let expr = s
                .lower_text(&source)
                .map_err(|e| e.with_input_source(source))?;
            return self.push_expression(s, expr, true);
        }
        self.values.push(value);
        Ok(())
    }

    pub(super) fn dispatch_prepared(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        if s.vm_unregistered_head(&name) {
            return self.general_call(s, name, args);
        }
        use super::routes::{Issue, State, descriptor};
        let route = descriptor(&name);
        if s.engine
            .state(route, s.builtin_dispatch_spec_for_symbol(&name))
            == State::Structural
        {
            self.values
                .push(Expr::call_with_shared_args(system_expr(name.name()), args));
            return Ok(());
        }
        let fixture = s.vm_witness_admitted(name);
        if !fixture {
            if let Some(binding) = s.engine.extension_epoch(name) {
                return self.extension(s, name, args, binding, enclosing);
            }
        }
        let handler = match super::dispatch::admit_route(s, name, fixture)? {
            Err(denied) => {
                self.values.push(denied);
                return Ok(());
            }
            Ok(handler) => handler,
        };
        #[cfg(any(test, feature = "test-continuation-slots"))]
        if fixture {
            let step = s.vm_run_witness(name, &args)?;
            return self.scope_step(s, step);
        }
        let value = match route.and_then(|d| d.issue) {
            Some(Issue::Library) => {
                self.frames.push(Frame::Library(Box::new(
                    super::reconstruct::library::LibraryCall::new(name, args, self.values.len()),
                )));
                return Ok(());
            }
            Some(Issue::Association) => {
                return self.association(s, name, args);
            }
            Some(Issue::Native) => {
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
                        s.invoke_vm_handler(handler, name, &args)?
                    }
                }
            }
            Some(Issue::LazyConstructor) => s.invoke_vm_handler(handler, name, &args)?,
            Some(Issue::Feedback) => {
                self.frames.push(Frame::Feedback(Box::new(Feedback {
                    name,
                    args,
                    cursor: Cursor::Start,
                    awaiting_answer: false,
                    base: self.values.len(),
                })));
                return Ok(());
            }
            Some(Issue::Reconstruct) => {
                self.frames.push(Frame::Reconstruct(Box::new(
                    super::reconstruct::Reconstruction::new(name, args, self.values.len()),
                )));
                return Ok(());
            }
            Some(Issue::If) => {
                if !(2..=4).contains(&args.len()) {
                    s.invalid_call_with_arg_range("If", &args, 2, 4)
                } else {
                    let code = self.program.prepared_if(s, args, self.values.len())?;
                    self.frames.push(Frame::Code(code));
                    return Ok(());
                }
            }
            None => return Err(error("instruction has no prepared route")),
            Some(Issue::Scope) => {
                let step = super::scope::start(s, name, args, handler)?;
                return self.scope_step(s, step);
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

/// These instructions can prepare a new frame using borrowed caller locals.
impl Code {
    pub(super) fn literal_fold(
        &self,
        s: &mut Session,
        template: &Held,
        body: usize,
        values: &mut Vec<Expr>,
    ) -> Result<Option<Frame>, EvalError> {
        let Expr::Call { args, .. } = template.instantiate(&self.locals) else {
            return Err(error("invalid compiled Fold"));
        };
        let function = admitted(s, "Function")?;
        if let Err(denied) = admitted(s, "Fold")? {
            values.push(denied);
            return Ok(None);
        }
        if let Err(denied) = function {
            let mut operands = args.to_vec();
            operands[0] = denied;
            return Ok(Some(Frame::Feedback(Box::new(Feedback {
                name: Symbol::system("Fold"),
                args: operands.into(),
                cursor: Cursor::Start,
                awaiting_answer: false,
                base: values.len(),
            }))));
        }
        let (each, seed) = Each::prepared_fold(body, &args, values.len(), &self.locals)
            .ok_or_else(|| error("invalid compiled Fold operands"))?;
        values.push(seed);
        Ok(Some(Frame::Each(each)))
    }

    pub(super) fn feedback(
        &self,
        s: &mut Session,
        name: Symbol,
        n: usize,
        body: Option<usize>,
        values: &mut Vec<Expr>,
    ) -> Result<Option<Frame>, EvalError> {
        let operands = take(values, self.base, n)?;
        if let Err(denied) = admitted_symbol(s, name)? {
            values.push(denied);
            return Ok(None);
        }
        if let Some((each, seed)) =
            body.and_then(|block| Each::prepared_fold(block, &operands, values.len(), &self.locals))
        {
            values.push(seed);
            return Ok(Some(Frame::Each(each)));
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
        Ok(Some(Frame::Feedback(Box::new(Feedback {
            name,
            args,
            cursor: Cursor::Start,
            awaiting_answer: false,
            base: values.len(),
        }))))
    }

    pub(super) fn prepare_arguments(
        &mut self,
        s: &mut Session,
        source: &Held,
        end: usize,
        values: &mut Vec<Expr>,
    ) -> Result<Option<Frame>, EvalError> {
        let head = values.last().ok_or_else(|| error("missing call head"))?;
        check_head(s, head)?;
        let attrs = s.call_preparation_metadata(head).attributes();
        if attrs.hold_attribute() == crate::runtime::HoldAttribute::None && !attrs.sequence_hold() {
            return Ok(None);
        }
        let Expr::Call { args, .. } = source.instantiate(&self.locals) else {
            return Err(error("invalid application source"));
        };
        let head = pop(values, self.base)?;
        self.pc = end;
        Ok(Some(Frame::Prepared(Box::new(
            super::prepared::Prepared::application(head, args, attrs, values.len()),
        ))))
    }
}

/// An identity-free System symbol already is the canonical System symbol:
/// both are the same interned `(context, name)` pair. Generated identities
/// and other contexts keep the historical text canonicalization.
fn is_plain_system_symbol(name: &Symbol) -> bool {
    name.is_system() && name.identity().is_none()
}

/// The head expression that normalizes prepared arguments. An identity-free
/// System handle can stand in for the canonical lookup; anything else keeps
/// the historical text path.
fn normalized_call_head(name: Symbol) -> Expr {
    if is_plain_system_symbol(&name) {
        return Expr::Atom(Atom::Symbol(name));
    }
    #[cfg(test)]
    record_text_head_lookup();
    system_expr(name.name())
}

/// Live sandbox admission switch for a System builtin name. The admitted
/// handler, definitions check and attribute read stay inside the called
/// routine; only the redundant canonical symbol lookup is skipped.
fn admit_system_name(s: &mut Session, name: Symbol) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    if is_plain_system_symbol(&name) {
        return admitted_symbol(s, name);
    }
    #[cfg(test)]
    record_text_head_lookup();
    admitted(s, name.name())
}

pub(super) fn dispatch_arguments(
    s: &mut Session,
    name: Symbol,
    args: Vec<Expr>,
    splice: &[bool],
    ordinary: bool,
) -> SharedArgs {
    if !ordinary {
        return args.into();
    }
    let attrs = s.attribute_set_for_symbol(&name);
    let mut prepared = Vec::with_capacity(args.len());
    for (arg, &splice) in args.into_iter().zip(splice) {
        crate::runtime::append_prepared_argument(&mut prepared, arg, splice, attrs.sequence_hold());
    }
    s.normalize_call_args_shared(&normalized_call_head(name), prepared.into(), attrs)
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

#[cfg(test)]
thread_local! {
    static TEXT_HEAD_LOOKUPS: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

#[cfg(test)]
fn record_text_head_lookup() {
    TEXT_HEAD_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
}

#[cfg(test)]
pub(in crate::runtime) fn text_head_lookups() -> usize {
    TEXT_HEAD_LOOKUPS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(in crate::runtime) fn reset_text_head_lookups() {
    TEXT_HEAD_LOOKUPS.with(|lookups| lookups.set(0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rum_core::SYSTEM_CONTEXT;

    fn plus_args() -> Vec<Expr> {
        let nested = Expr::call(
            system_expr("Plus"),
            vec![Expr::integer(2_i64.into()), Expr::integer(3_i64.into())],
        );
        vec![Expr::integer(1_i64.into()), nested]
    }

    #[test]
    fn identity_free_system_head_skips_the_text_lookup() {
        let mut session = Session::new();
        reset_text_head_lookups();
        let normalized = dispatch_arguments(
            &mut session,
            Symbol::system("Plus"),
            plus_args(),
            &[false, false],
            true,
        );
        assert_eq!(normalized.as_ref().len(), 3);
        assert_eq!(text_head_lookups(), 0);
    }

    #[test]
    fn identity_bearing_system_head_keeps_the_canonical_lookup() {
        let mut session = Session::new();
        reset_text_head_lookups();
        let identity = Symbol::with_identity(SYSTEM_CONTEXT, "Plus", 7);
        let normalized =
            dispatch_arguments(&mut session, identity, plus_args(), &[false, false], true);
        assert_eq!(normalized.as_ref().len(), 3);
        assert_eq!(text_head_lookups(), 1);
    }

    #[test]
    fn admission_reuses_an_identity_free_handle() {
        reset_text_head_lookups();
        let mut session = Session::new();
        let _ = admit_system_name(&mut session, Symbol::system("Association"));
        assert_eq!(text_head_lookups(), 0);
        let identity = Symbol::with_identity(SYSTEM_CONTEXT, "Association", 9);
        let _ = admit_system_name(&mut session, identity);
        assert_eq!(text_head_lookups(), 1);
    }
}
