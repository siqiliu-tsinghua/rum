//! VM instructions used by feedback callbacks, including the held operations
//! which must leave their pending store or selected branch on the VM stacks.
use super::control::{CallComparison, CallSource, Held};
use super::dispatch::{admitted, admitted_symbol, dispatch};
use super::error;
use super::feedback::{Cursor, Feedback};
use super::frames::{Code, Each, Frame};
use super::machine::{Machine, pop, take};
use super::profile::{End, Turn};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    ASSOCIATION_INDEX_THRESHOLD, Attribute, BuiltinFn, EvalError, FunctionSpec, Session,
    call_items_with_head, expr_as_symbol, is_system_symbol_name, parse_function,
    substitute_lexical_bindings, substitute_slots, system_expr,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};
use std::collections::BTreeSet;

mod arithmetic;
mod callable;
mod operand15;
mod rules15;
pub(super) use arithmetic::literal_operands;
pub(super) use callable::{data_owner, may_have_tag, supported_user_attributes};
pub(super) use operand15::{take_user_operand, unobserved};
mod definitions;
pub(in crate::runtime) use definitions::own_value;
pub(super) use definitions::{
    after_stored, direct_own_value_atom, has_own_guards, own_guard, supported_upvalues, upvalue,
};

/// A cheap sufficient fixed-point condition for evaluated data expressions.
/// The completion path otherwise walks large values through the call-stability
/// cache, which inserts one entry per association entry and thrashes its cap.
pub(in crate::runtime::vm) fn stable_data(s: &mut Session, expr: &Expr) -> bool {
    let mut budget = STABLE_DATA_SHALLOW_NODES;
    match stable_data_shallow(s, expr, 0, &mut budget) {
        Some(stable) => stable,
        None => stable_data_iterative(s, expr),
    }
}

const STABLE_DATA_SHALLOW_DEPTH: u8 = 24;
const STABLE_DATA_SHALLOW_NODES: u16 = 64;

#[inline]
fn stable_data_shallow(s: &mut Session, expr: &Expr, depth: u8, budget: &mut u16) -> Option<bool> {
    if depth >= STABLE_DATA_SHALLOW_DEPTH || *budget == 0 {
        return None;
    }
    *budget -= 1;
    match expr {
        Expr::Atom(Atom::Symbol(name)) => return Some(s.symbol_is_atom_evaluation_stable(name)),
        Expr::Atom(_) => return Some(true),
        Expr::Call { head, args } => {
            let Some(name) = expr_as_symbol(head).copied() else {
                return Some(false);
            };
            if !name.is_system() {
                return Some(false);
            }
            if !stable_data_attributes_ok(s, &name) {
                return Some(false);
            }
            match name.name() {
                "List" | "Association" | "Rule" | "Key" => {
                    if args.len() > usize::from(*budget) {
                        return None;
                    }
                    for arg in args.iter() {
                        match arg {
                            Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::String(_)) => {}
                            Expr::Atom(Atom::Symbol(symbol)) => {
                                if !s.symbol_is_atom_evaluation_stable(symbol) {
                                    return Some(false);
                                }
                            }
                            Expr::Call { .. } => {
                                match stable_data_shallow(s, arg, depth + 1, budget) {
                                    Some(true) => (),
                                    other => return other,
                                }
                            }
                        }
                    }
                    Some(true)
                }
                "RuleDelayed" => Some(true),
                "Pattern" if name.identity().is_none() => {
                    if !s.symbol_is_atom_evaluation_stable(&name)
                        || !s
                            .definitions
                            .get(&name)
                            .is_none_or(|definition| definition.is_empty())
                    {
                        return Some(false);
                    }
                    let [Expr::Atom(Atom::Symbol(binding)), body] = &args[..] else {
                        return Some(false);
                    };
                    if !s.symbol_is_atom_evaluation_stable(binding) {
                        return Some(false);
                    }
                    stable_data_shallow(s, body, depth + 1, budget)
                }
                "Blank" if name.identity().is_none() && args.is_empty() => Some(
                    s.symbol_is_atom_evaluation_stable(&name)
                        && s.definitions
                            .get(&name)
                            .is_none_or(|definition| definition.is_empty()),
                ),
                _ => Some(false),
            }
        }
    }
}

#[inline]
fn stable_data_attributes_ok(s: &Session, name: &Symbol) -> bool {
    let default_attributes = match name.name() {
        "List" => crate::runtime::AttributeSet::empty(),
        "Association" | "Rule" | "Key" | "RuleDelayed" | "Pattern" | "Blank" => {
            crate::runtime::AttributeSet::empty().with(crate::runtime::Attribute::Protected)
        }
        _ => return false,
    };
    if s.attributes.is_empty() {
        return true;
    }
    if name.identity().is_some() {
        stable_identity_attributes(s, name)
    } else {
        !s.attributes
            .get(name)
            .is_some_and(|attributes| *attributes != default_attributes)
    }
}

fn stable_data_iterative(s: &mut Session, expr: &Expr) -> bool {
    match expr {
        Expr::Atom(Atom::Symbol(name)) => return s.symbol_is_atom_evaluation_stable(name),
        Expr::Atom(_) => return true,
        Expr::Call { head, .. } if !expr_as_symbol(head).is_some_and(Symbol::is_system) => {
            return false;
        }
        _ => (),
    }
    if let Expr::Call { head, args } = expr {
        if let Some(name) = expr_as_symbol(head) {
            if name.is_system_name("List")
                && stable_data_attributes_ok(s, name)
                && args.iter().all(|arg| {
                    matches!(
                        arg,
                        Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::String(_))
                    )
                })
            {
                return true;
            }
        }
    }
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
                if !name.is_system() || !stable_data_attributes_ok(s, name) {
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
                let default_attributes = match name.name() {
                    "List" => crate::runtime::AttributeSet::empty(),
                    "Association" | "Rule" | "Key" | "RuleDelayed" => {
                        crate::runtime::AttributeSet::empty()
                            .with(crate::runtime::Attribute::Protected)
                    }
                    _ => return false,
                };
                if !s.attributes.is_empty() {
                    if name.identity().is_some() {
                        if s.attribute_set_for_symbol(name)
                            != crate::runtime::default_system_attribute_set(name)
                        {
                            return false;
                        }
                    } else if s
                        .attributes
                        .get(name)
                        .is_some_and(|attributes| *attributes != default_attributes)
                    {
                        return false;
                    }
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
/// Hold joins this shape list only when the stability proof has admitted a
/// canonical Hold whose direct arguments have no Evaluate/Unevaluated escape
/// and no Sequence splice.
fn inert_data_head(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, .. }
            if matches!(
                expr_as_symbol(head),
                Some(name)
                    if name.is_system()
                        && matches!(
                            name.name(),
                            "Hold" | "List" | "Rule" | "Key" | "RuleDelayed"
                        )
            )
    )
}

/// A small `Association` literal whose arguments are already canonical
/// flat immediate-rule entries with distinct keys, and whose parts all
/// evaluate to themselves. Such a literal needs neither canonicalization
/// nor entry-form rendering, so it can be delivered as inert data.
///
/// The proof must stay inside `cached_expr_is_evaluation_stable`: a hosted
/// literal frame rechecks its value through that predicate, so a part the
/// cache rejects would bounce between the literal fast path and the recheck.
/// `Key` is therefore not admitted even though `Key[x]` returns itself.
fn stable_association_literal(session: &mut Session, expr: &Expr) -> bool {
    let Expr::Call { head, args } = expr else {
        return false;
    };
    let Some(name) = expr_as_symbol(head) else {
        return false;
    };
    if !name.is_system_name("Association") || args.len() > ASSOCIATION_INDEX_THRESHOLD {
        return false;
    }
    let mut pending = vec![expr];
    while let Some(node) = pending.pop() {
        match node {
            Expr::Atom(Atom::Symbol(symbol)) => {
                if !session.symbol_is_atom_evaluation_stable(symbol) {
                    return false;
                }
            }
            Expr::Atom(_) => (),
            Expr::Call { head, args } => {
                let Some(name) = expr_as_symbol(head) else {
                    return false;
                };
                if !name.is_system()
                    || !session.symbol_is_atom_evaluation_stable(name)
                    || !stable_data_attributes_ok(session, name)
                {
                    return false;
                }
                match name.name() {
                    "Association" => {
                        if args.len() > ASSOCIATION_INDEX_THRESHOLD {
                            return false;
                        }
                        for (index, entry) in args.iter().enumerate() {
                            let Expr::Call { head, args: parts } = entry else {
                                return false;
                            };
                            let Some(rule) = expr_as_symbol(head) else {
                                return false;
                            };
                            if !rule.is_system_name("Rule")
                                || parts.len() != 2
                                || !session.symbol_is_atom_evaluation_stable(rule)
                                || !stable_data_attributes_ok(session, rule)
                            {
                                return false;
                            }
                            for earlier in &args[..index] {
                                if let Expr::Call {
                                    head,
                                    args: earlier_parts,
                                } = earlier
                                {
                                    if expr_as_symbol(head)
                                        .is_some_and(|name| name.is_system_name("Rule"))
                                        && earlier_parts.get(0) == parts.get(0)
                                    {
                                        return false;
                                    }
                                }
                            }
                            pending.extend(parts.iter().rev());
                        }
                    }
                    "List" => {
                        if session
                            .cached_builtin_dispatch_spec_for_symbol(&name)
                            .is_some()
                            || session.definitions.get(&name).is_some_and(|definition| {
                                !definition.down_values.is_empty()
                                    || !definition.sub_values.is_empty()
                            })
                        {
                            return false;
                        }
                        pending.extend(args.iter());
                    }
                    "Rule" => {
                        if args.len() != 2 {
                            return false;
                        }
                        pending.extend(args.iter());
                    }
                    // The cache checks only a held rule's left-hand side.
                    "RuleDelayed" => {
                        if args.len() != 2 {
                            return false;
                        }
                        pending.push(&args[0]);
                    }
                    _ => return false,
                }
            }
        }
    }
    true
}

fn flat_canonical_association_args(args: &[Expr]) -> bool {
    if args.len() > ASSOCIATION_INDEX_THRESHOLD {
        return false;
    }
    for (index, entry) in args.iter().enumerate() {
        let Expr::Call { head, args: parts } = entry else {
            return false;
        };
        if !(is_system_symbol_name(head, "Rule") || is_system_symbol_name(head, "RuleDelayed"))
            || parts.len() != 2
        {
            return false;
        }
        for earlier in &args[..index] {
            let Expr::Call {
                args: earlier_parts,
                ..
            } = earlier
            else {
                return false;
            };
            if earlier_parts.get(0) == parts.get(0) {
                return false;
            }
        }
    }
    true
}

pub(in crate::runtime::vm) fn hostable_call_is_stable(session: &mut Session, expr: &Expr) -> bool {
    match expr {
        Expr::Call { head, .. }
            if expr_as_symbol(head).is_some_and(|name| name.is_system_name("Hold")) =>
        {
            session.hold_literal_fixed_point(expr)
        }
        _ => session.cached_expr_is_evaluation_stable(expr),
    }
}

/// Plain nested list data whose calls are all `List`. Rule, key and held-rule
/// own values keep their selected-read and owner-accounting paths.
fn plain_list_data(expr: &Expr) -> bool {
    let Expr::Call { head, args } = expr else {
        return false;
    };
    expr_as_symbol(head).is_some_and(|name| name.is_system_name("List"))
        && args.iter().all(plain_list_argument)
}

fn plain_list_argument(expr: &Expr) -> bool {
    match expr {
        Expr::Atom(_) => true,
        Expr::Call { .. } => plain_list_data(expr),
    }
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
    PrepareArguments(Held, usize),
    Apply(usize),
    Input(usize),
    ParseReply,
    DispatchPrepared(Symbol, Vec<bool>, bool),
    ResolveBuild(usize),
    Build(
        Symbol,
        crate::runtime::AttributeSet,
        Vec<(crate::runtime::CallArgumentMode, bool)>,
    ),
}

mod build;
pub(super) use build::{Built, append_argument, observes_memory, plan_argument};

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
            Op::Build(_, _, slots) => visitor.visit_vm_capacity(
                slots.capacity(),
                size_of::<(crate::runtime::CallArgumentMode, bool)>(),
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
        self.push_frame(Frame::Code(code));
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
                || (inert_data_head(&expr) && hostable_call_is_stable(session, &expr))
                || stable_association_literal(session, &expr))
        {
            self.push_frame(Frame::Literal(Some(expr)));
            return Ok(());
        }
        if let Expr::Atom(Atom::Symbol(name)) = &expr {
            if !self.program.tracing
                && self.program.profile.is_none()
                && session.current_memory_limit.is_none()
                && unobserved(&self.program, session)
            {
                #[cfg(test)]
                let observed = crate::runtime::vm::machine::probe::observing_turns();
                #[cfg(not(test))]
                let observed = false;
                if !observed {
                    let name = *name;
                    return self.push_unstable_symbol(session, name);
                }
            }
        }
        if let Expr::Call { head, args } = &expr {
            if let Expr::Atom(Atom::Symbol(name)) = head.as_ref() {
                if name.is_system()
                    && name.identity().is_none()
                    && arithmetic::literal_numeric_head(name)
                    && !self.program.tracing
                    && self.program.profile.is_none()
                    && session.current_memory_limit.is_none()
                    && session.resource_limits.evaluation_pass_limit > 1
                    && unobserved(&self.program, session)
                {
                    #[cfg(test)]
                    let observed = crate::runtime::vm::machine::probe::observing_turns();
                    #[cfg(not(test))]
                    let observed = false;
                    if !observed {
                        if let Some(value) = Self::literal_numeric_call(session, *name, args)? {
                            self.values.push(value);
                            return Ok(());
                        }
                    }
                }
            }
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
        self.push_frame(Frame::Code(code));
        Ok(())
    }

    pub(super) fn user_call(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        profile: &mut crate::runtime::vm::profile::Active,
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
        self.general_call(s, name, args, profile)
    }

    pub(super) fn primitive(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        if name.is_system_name("Association") {
            let value = match admit_system_name(s, name)? {
                Ok(_) => return self.association(s, name, args.into()),
                Err(denied) => denied,
            };
            self.values.push(value);
            return Ok(());
        }
        if matches!(name.name(), "UpValues" | "DownValues" | "OwnValues") {
            self.values.push(dispatch(s, name, args.into())?);
            return Ok(());
        }
        self.eager_primitive(s, name, args, profile)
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
        profile: &mut super::profile::Active,
    ) -> Result<(), EvalError> {
        use super::routes::{Issue, descriptor};
        let route = descriptor(&name);
        let fixture = s.vm_witness_admitted(name);
        if !fixture {
            if let Some(binding) = s.engine.extension_epoch(name) {
                return self.extension(s, name, args, binding, enclosing, profile);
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
        let issue = route.and_then(|d| d.issue);
        if self.program.profile.is_some() && !matches!(issue, Some(Issue::Native)) {
            profile.admitted(s, self.frames.len(), name, args.len(), true);
        }
        let value = match issue {
            Some(Issue::First) => {
                self.push_frame(Frame::Library(Box::new(
                    super::reconstruct::library::LibraryCall::first(name, args, self.values.len()),
                )));
                return Ok(());
            }
            Some(Issue::Library) => {
                self.push_frame(Frame::Library(Box::new(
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
                match self.listable(s, &head, &args, attrs, profile)? {
                    crate::runtime::ThreadingDispatch::Threaded(call) => {
                        return self.push_expression(s, call, false);
                    }
                    crate::runtime::ThreadingDispatch::Mismatch => {
                        Expr::call_with_shared_args(head, args)
                    }
                    crate::runtime::ThreadingDispatch::NotApplicable => {
                        if self.program.profile.is_some() {
                            profile.admitted(s, self.frames.len(), name, args.len(), true);
                        }
                        self.publish_output_caller(s, name);
                        s.invoke_vm_body(handler, name, &args)?
                    }
                }
            }
            Some(Issue::LazyConstructor) => {
                self.publish_output_caller(s, name);
                s.invoke_vm_body(handler, name, &args)?
            }
            Some(Issue::Feedback) => {
                self.push_frame(Frame::Feedback(Box::new(Feedback {
                    name,
                    args,
                    cursor: Cursor::Start,
                    awaiting_answer: false,
                    base: self.values.len(),
                })));
                return Ok(());
            }
            Some(Issue::Reconstruct) => {
                if name.is_system_name("MatchQ") && unobserved(&self.program, s) {
                    if let Some(matched) = s.fast_match_q_blank_value(args.as_ref()) {
                        self.values.push(super::reconstruct::boolean(matched));
                        return Ok(());
                    }
                } else if name.is_system_name("ReplaceAll") {
                    if let Some(value) = self.fast_replace_all_atom(s, args.as_ref()) {
                        self.values.push(value);
                        return Ok(());
                    }
                }
                self.push_frame(Frame::Reconstruct(Box::new(
                    super::reconstruct::Reconstruction::new(name, args, self.values.len()),
                )));
                return Ok(());
            }
            Some(Issue::PreparedControl) if s.vm_accounted_compound(name) => {
                return self.accounted_compound(s, name, handler, args, enclosing);
            }
            Some(Issue::PreparedControl) => {
                if name.is_system_name("If") && !(2..=4).contains(&args.len()) {
                    s.invalid_call_with_arg_range("If", &args, 2, 4)
                } else {
                    let code = self
                        .program
                        .prepared_control(s, name, args, self.values.len())?;
                    self.push_frame(Frame::Code(code));
                    return Ok(());
                }
            }
            None => return Err(error("instruction has no prepared route")),
            Some(Issue::Scope) => {
                let step = super::scope::start(s, name, args, handler, &self.program)?;
                if self.program.profile.is_some()
                    && name.is_system_name("Module")
                    && matches!(&step, super::scope::Next::Eval(..))
                {
                    use crate::runtime::profiling::logical::{Outcome, PhaseKey};
                    profile.phase(
                        s,
                        self.frames.len(),
                        super::profile::End::Next,
                        PhaseKey::ModuleInitializers,
                        Outcome::Ok,
                    );
                }
                return self.scope_step(s, step);
            }
        };
        self.values.push(value);
        Ok(())
    }

    /// An already normalized flat application on scalar data is a fixed
    /// point even though the general call-effect cache must conservatively
    /// say that a Flat head *can* rewrite. Don't reissue a second block.
    fn flat_scalar_data(s: &mut Session, expr: &Expr) -> bool {
        let Expr::Call { head, args } = expr else {
            return false;
        };
        let Some(name) = expr_as_symbol(head).filter(|name| !name.is_system()) else {
            return false;
        };
        let attrs = s.attribute_set_for_symbol(name);
        attrs.contains(Attribute::Flat)
            && !attrs.contains(Attribute::Orderless)
            && !s.has_up_value_definitions
            && s.definitions.get(name).is_none_or(|d| d.is_empty())
            && s.symbol_is_atom_evaluation_stable(name)
            && args
                .iter()
                .all(crate::runtime::expr_is_self_evaluating_atom)
    }

    pub(in crate::runtime::vm) fn completing_pass(&self) -> Option<usize> {
        if let Some(Frame::Code(code)) = self.frames.last() {
            let block = &self.program.blocks[code.block];
            if code.pc == block.len() && code.next_completion == block.completions.len() {
                return (!code.delegated).then_some(code.passes);
            }
        }
        Some(1)
    }

    pub(super) fn push_call_stage(&mut self, s: &Session, call: Expr) -> Result<(), EvalError> {
        let mut code = self
            .program
            .temporary_code(s, call, self.values.len(), false, None)?;
        code.delegated = true;
        self.push_frame(Frame::Code(code));
        Ok(())
    }

    // Specialize on the source, not a wrapper forwarding the owned result
    // through a second call for every ordinary completion.
    pub(in crate::runtime::vm) fn finish_call<'a, const TRACKED: bool>(
        &mut self,
        s: &mut Session,
        source: impl Into<CallSource<'a>>,
        result: Expr,
    ) -> Result<(), EvalError> {
        let (comparison, trace_source) = match source.into() {
            CallSource::Actual(before) => (
                CallComparison::compare(before, &result),
                self.program.tracing.then_some(before),
            ),
            CallSource::Compared(proof) => (proof, None),
        };
        if let CallComparison::Changed { stored_value } = comparison {
            let Some(passes) = self.completing_pass() else {
                self.values.push(result);
                return Ok(());
            };
            if let Some(before) = trace_source {
                super::trace::pass(s, before, &result);
            }
            // As in Session::evaluate, a changed answer needs a pass even
            // if the next stability check can immediately return it.
            let limit = s.resource_limits.evaluation_pass_limit;
            if passes >= limit {
                return Err(EvalError::EvaluationPassLimitExceeded { limit });
            }
            // Closed-data answers need no stability walk; retaining a fresh
            // occurrence for them thrashes the cache on trace/monitor work.
            // A Set completion returns the stored definition value: keep its
            // stability proof so later incremental list updates can consume it.
            if !stored_value && stable_data(s, &result) {
                self.values.push(result);
                return Ok(());
            }
            if !hostable_call_is_stable(s, &result) && !Self::flat_scalar_data(s, &result) {
                // The next pass is an evaluation root. In particular, a
                // re-headed scalar user call must keep its own completion.
                if TRACKED && self.settled_root(s, &result) {
                    self.values.push(result);
                    return Ok(());
                }
                self.push_expression(s, result, true)?;
                if TRACKED {
                    self.settle_operands();
                }
                if let Some(Frame::Code(code)) = self.frames.last_mut() {
                    code.passes = passes + 1;
                }
                return Ok(());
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
        let direct = !matches!(
            args.as_ref(),
            [one] if call_items_with_head(one, &system_expr("List")).is_some()
        );
        let fast_stable = direct
            && flat_canonical_association_args(items)
            && items.iter().all(|entry| match entry {
                Expr::Call { args: parts, .. } => s.cached_expr_is_evaluation_stable(&parts[0]),
                _ => false,
            });
        if fast_stable {
            self.values.push(Expr::call_with_shared_args(
                system_expr("Association"),
                args,
            ));
            return Ok(());
        }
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
            self.push_frame(Frame::Feedback(Box::new(Feedback {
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
        profile: Option<Turn<'_>>,
    ) -> Result<Option<Frame>, EvalError> {
        let Expr::Call { args, .. } = template.instantiate(&self.locals) else {
            return Err(error("invalid compiled Fold"));
        };
        let function = admitted(s, "Function")?;
        if let Err(denied) = admitted(s, "Fold")? {
            values.push(denied);
            return Ok(None);
        }
        if let Some(mut turn) = profile {
            turn.builtin(s, End::Next, Symbol::system("Fold"), args.len());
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
        Ok(Some(Frame::Each(Box::new(each))))
    }

    pub(super) fn feedback(
        &self,
        s: &mut Session,
        name: Symbol,
        n: usize,
        body: Option<usize>,
        values: &mut Vec<Expr>,
        profile: Option<Turn<'_>>,
    ) -> Result<Option<Frame>, EvalError> {
        let operands = take(values, self.base, n)?;
        if let Err(denied) = admitted_symbol(s, name)? {
            values.push(denied);
            return Ok(None);
        }
        if let Some(mut turn) = profile {
            turn.builtin(s, End::Next, name, n);
        }
        if let Some((each, seed)) =
            body.and_then(|block| Each::prepared_fold(block, &operands, values.len(), &self.locals))
        {
            values.push(seed);
            return Ok(Some(Frame::Each(Box::new(each))));
        }
        let head = Expr::Atom(Atom::Symbol(name));
        let attrs = s.attribute_set_for_symbol(&name);
        let mut prepared = Vec::with_capacity(operands.len());
        for operand in operands {
            append_argument(&mut prepared, operand, true, attrs.sequence_hold(), false);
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
        #[cfg(test)] listener: Option<super::oracle::Key>,
    ) -> Result<Option<Frame>, EvalError> {
        let head = values.last().ok_or_else(|| error("missing call head"))?;
        if let Some(name) = expr_as_symbol(head) {
            if name.is_system() || !supported_user_attributes(s, name) {
                return Err(error("unsupported attributes on user call"));
            }
            let attrs = s.attribute_set_for_symbol(name);
            if self.pc < end
                && attrs.hold_attribute() == crate::runtime::HoldAttribute::None
                && !attrs.sequence_hold()
                && matches!(&source.expr, Expr::Call { head, args } if expr_as_symbol(head) == Some(name)
                    || expr_as_symbol(head).is_some() && args.iter().all(crate::runtime::expr_is_self_evaluating_atom))
                && self
                    .locals
                    .iter()
                    .all(crate::runtime::expr_is_self_evaluating_atom)
            {
                return Ok(None);
            }
        } else if self.pc < end && self.locals.is_empty() {
            // Only the actual resolved base can authorize the inline plan.
            // A changed base or SubValuesHoldAll selects live preparation.
            if let (Some(owner), Expr::Call { head: raw, .. }) = (data_owner(head), &source.expr) {
                if data_owner(raw) == Some(owner)
                    && s.call_preparation_metadata(head).attributes().is_empty()
                {
                    return Ok(None);
                }
            }
        }
        let application = super::prepared::Application::capture(
            s,
            head,
            #[cfg(test)]
            listener,
        )?;
        let Expr::Call { args, .. } = source.instantiate(&self.locals) else {
            return Err(error("invalid application source"));
        };
        let head = pop(values, self.base)?;
        self.pc = end;
        Ok(Some(Frame::Prepared(Box::new(
            super::prepared::Prepared::application(head, args, application, values.len()),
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
        append_argument(&mut prepared, arg, splice, attrs.sequence_hold(), false);
    }
    s.normalize_call_args_shared(&normalized_call_head(name), prepared.into(), attrs)
}

pub(super) fn list_arguments(args: Vec<Expr>) -> Vec<Expr> {
    let mut prepared = Vec::with_capacity(args.len());
    for arg in args {
        append_argument(&mut prepared, arg, true, false, true);
    }
    prepared
}

pub(super) fn user_arguments(args: Vec<Expr>) -> SharedArgs {
    if args.iter().all(|a| matches!(a, Expr::Atom(_))) {
        return args.into();
    }
    let mut prepared = Vec::with_capacity(args.len());
    for value in args {
        append_argument(&mut prepared, value, true, false, false);
    }
    prepared.into()
}

// Keep identity resolution out of the common stable-data check. Inlining it
// spills registers even for plain List and Association heads with no overrides.
#[inline(never)]
fn stable_identity_attributes(s: &Session, name: &Symbol) -> bool {
    s.attribute_set_for_symbol(name) == crate::runtime::default_system_attribute_set(name)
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
    use crate::runtime::{BuiltinSpec, MemoryGrowthContract};
    use rum_core::SYSTEM_CONTEXT;

    fn install_test_comparisons(session: &mut Session) {
        fn compare(
            _session: &mut Session,
            head: &Expr,
            args: &SharedArgs,
        ) -> Result<Expr, EvalError> {
            let name = expr_as_symbol(head).expect("comparison head").name();
            let values = args
                .iter()
                .map(|arg| match arg {
                    Expr::Atom(Atom::Integer(value)) => {
                        value.to_string().parse::<i64>().expect("test integer")
                    }
                    other => panic!("unexpected comparison operand: {other:?}"),
                })
                .collect::<Vec<_>>();
            let result = match name {
                "Greater" => values.windows(2).all(|pair| pair[0] > pair[1]),
                "Less" => values.windows(2).all(|pair| pair[0] < pair[1]),
                "GreaterEqual" => values.windows(2).all(|pair| pair[0] >= pair[1]),
                "LessEqual" => values.windows(2).all(|pair| pair[0] <= pair[1]),
                "Equal" => values.windows(2).all(|pair| pair[0] == pair[1]),
                "Unequal" => {
                    let mut seen = std::collections::BTreeSet::new();
                    values.iter().all(|value| seen.insert(*value))
                }
                _ => panic!("unexpected comparison head: {name}"),
            };
            Ok(system_expr(if result { "True" } else { "False" }))
        }
        for name in [
            "Greater",
            "Less",
            "GreaterEqual",
            "LessEqual",
            "Equal",
            "Unequal",
        ] {
            session.register_vm_fixture(
                BuiltinSpec::ordinary(
                    name,
                    "test comparison",
                    compare,
                    MemoryGrowthContract::Delegated,
                )
                .protected(),
            );
        }
    }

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

    #[test]
    fn canonical_association_literal_fast_path_requires_flat_distinct_stable_entries() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        for (source, expected) in [
            ("<||>", true),
            ("<|a -> 1, b -> 2|>", true),
            ("<|a -> <|x -> 1, y -> 2|>, b -> 3|>", true),
            ("<|a -> {1, 2}|>", true),
            ("<|a -> (b :> 1 + 2)|>", true),
            ("<|a -> 1, a -> 2|>", false),
            ("<|a -> 1 + 2|>", false),
            ("<|a :> 1|>", false),
            ("<|Key[k] -> 1|>", false),
            ("<|a -> Key[k]|>", false),
            ("<|a -> ((1 + 2) :> 3)|>", false),
            ("<|a -> Rule[b]|>", false),
            ("Association[{a -> 1}]", false),
            ("Association[Rule[a, 1], Rule[a, 2]]", false),
        ] {
            let expr = session.lower_text(source).unwrap();
            assert_eq!(
                stable_association_literal(&mut session, &expr),
                expected,
                "{source}"
            );
            if expected {
                assert!(
                    session.cached_expr_is_evaluation_stable(&expr),
                    "hosted literal must also be cache-stable: {source}"
                );
            }
        }
        session.eval_text("x = 5").unwrap();
        let dynamic = session.lower_text("<|a -> x|>").unwrap();
        assert!(!stable_association_literal(&mut session, &dynamic));
        let wide = format!(
            "Association[{}]",
            (1..=17)
                .map(|i| format!("Rule[k{i}, {i}]"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let wide = session.lower_text(&wide).unwrap();
        assert!(!stable_association_literal(&mut session, &wide));
    }

    #[test]
    fn pattern_blank_constructor_stability_rejects_dynamic_heads_and_bodies() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        let stable = session
            .lower_text("List[Pattern[b, Blank[]], {1, {2, b}}]")
            .unwrap();
        assert!(stable_data(&mut session, &stable));
        assert!(session.cached_expr_is_evaluation_stable(&stable));

        let mut own_value = Session::new();
        own_value.eval_text("b = 5").unwrap();
        let shadowed = own_value.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut own_value, &shadowed));
        assert_eq!(
            own_value
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "Pattern[5, Blank[]]"
        );

        let mut upvalue = Session::new();
        upvalue.eval_text("b /: Pattern[b, x_] := 42").unwrap();
        let guarded = upvalue.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut upvalue, &guarded));
        assert_eq!(
            upvalue
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "42"
        );

        let mut redefined = Session::new();
        for source in [
            "Unprotect[Pattern]",
            "Pattern[b_, Blank[]] := 42",
            "Protect[Pattern]",
        ] {
            let outcome = redefined.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        assert_eq!(
            redefined
                .eval_text("Pattern[b, Blank[]]")
                .unwrap()
                .value
                .to_string(),
            "42"
        );
        let redefined_expr = redefined.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut redefined, &redefined_expr));

        let mut blank_redefined = Session::new();
        for source in ["Unprotect[Blank]", "Blank[] := 7", "Protect[Blank]"] {
            let outcome = blank_redefined.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        assert_eq!(
            blank_redefined
                .eval_text("Blank[]")
                .unwrap()
                .value
                .to_string(),
            "7"
        );
        let blank_expr = blank_redefined.lower_text("Blank[]").unwrap();
        assert!(!stable_data(&mut blank_redefined, &blank_expr));

        let mut attributes = Session::new();
        for source in ["Unprotect[Pattern]", "SetAttributes[Pattern, Flat]"] {
            let outcome = attributes.eval_text(source).unwrap();
            assert!(
                outcome.messages.is_empty(),
                "{source}: {:?}",
                outcome.messages
            );
        }
        let changed = attributes.lower_text("Pattern[b, Blank[]]").unwrap();
        assert!(!stable_data(&mut attributes, &changed));
    }

    fn numeric_call(expr: &Expr) -> (Symbol, &SharedArgs) {
        let Expr::Call { head, args } = expr else {
            panic!("expected a call, got {expr:?}");
        };
        let Expr::Atom(Atom::Symbol(symbol)) = head.as_ref() else {
            panic!("expected a symbol head, got {head:?}");
        };
        (*symbol, args)
    }

    #[test]
    fn literal_numeric_call_evaluates_canonical_plus_and_total() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        install_test_comparisons(&mut session);
        for (source, expected) in [
            ("Plus[1, 2, 3]", "6"),
            ("Plus[1/2, 1/3]", "5/6"),
            ("Total[{3, 6}]", "9"),
            ("Total[{}]", "0"),
            ("Greater[-1, 0]", "False"),
            ("Greater[1, 0]", "True"),
            ("Less[1, 2]", "True"),
            ("GreaterEqual[0, 1]", "False"),
            ("LessEqual[1, 1]", "True"),
            ("Equal[1, 1]", "True"),
            ("Equal[1, 2]", "False"),
            ("Unequal[1, 2]", "True"),
            ("Greater[3, 2, 1]", "True"),
        ] {
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            let value = Machine::literal_numeric_call(&mut session, name, args)
                .unwrap()
                .unwrap_or_else(|| panic!("fast path declined {source}"));
            assert_eq!(value.to_string(), expected, "{source}");
        }
        for source in [
            "Plus[\"a\", \"b\"]",
            "Plus[1, x]",
            "Total[\"abc\"]",
            "Total[{1, x}]",
            "Total[{1, 2}, 2]",
            "Total[1]",
            "Total[{1, {2}}]",
            "Greater[1, \"a\"]",
            "Greater[\"a\", \"b\"]",
            "Greater[1]",
            "Equal[1, x]",
            "Unequal[\"a\", \"b\"]",
        ] {
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            assert!(
                Machine::literal_numeric_call(&mut session, name, args)
                    .unwrap()
                    .is_none(),
                "{source}"
            );
        }
    }

    #[test]
    fn literal_numeric_call_declines_changed_definitions_and_attributes() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let cases: [(&[&str], &str); 6] = [
            (
                &["Unprotect[Plus]", "Plus[a_, b_] := 42", "Protect[Plus]"],
                "Total[{3, 6}]",
            ),
            (
                &["Unprotect[Total]", "Total[x_] := 7", "Protect[Total]"],
                "Total[{3, 6}]",
            ),
            (
                &["Unprotect[Plus]", "ClearAttributes[Plus, Flat]"],
                "Plus[1, 2]",
            ),
            (
                &[
                    "Unprotect[List]",
                    "SetAttributes[List, Orderless]",
                    "Protect[List]",
                ],
                "Total[{3, 6}]",
            ),
            (
                &[
                    "Unprotect[Greater]",
                    "Greater[a_, b_] := True",
                    "Protect[Greater]",
                ],
                "Greater[-1, 0]",
            ),
            (
                &["Unprotect[Less]", "SetAttributes[Less, Listable]"],
                "Less[1, 2]",
            ),
        ];
        for (setup, source) in cases {
            let mut session = Session::new();
            install_test_comparisons(&mut session);
            for line in setup {
                let outcome = session.eval_text(line).unwrap();
                assert!(
                    outcome.messages.is_empty(),
                    "{line}: {:?}",
                    outcome.messages
                );
            }
            let expr = session.lower_text(source).unwrap();
            let (name, args) = numeric_call(&expr);
            assert!(
                Machine::literal_numeric_call(&mut session, name, args)
                    .unwrap()
                    .is_none(),
                "{setup:?} / {source}"
            );
        }
    }

    #[test]
    fn push_expression_evaluates_literal_numeric_calls_without_emitting_blocks() {
        let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
        let mut session = Session::new();
        install_test_comparisons(&mut session);
        let entry = session.lower_text("Null").unwrap();
        let mut machine = Machine::new(&session, entry).unwrap();
        let blocks = machine.program.blocks.len();
        for (source, expected) in [
            ("Plus[1, 2, 3]", "6"),
            ("Total[{3, 6}]", "9"),
            ("Greater[-1, 0]", "False"),
        ] {
            let expr = session.lower_text(source).unwrap();
            let before = machine.values.len();
            machine.push_expression(&mut session, expr, false).unwrap();
            assert_eq!(machine.values.len(), before + 1);
            assert_eq!(machine.values.last().unwrap().to_string(), expected);
        }
        assert_eq!(
            machine.program.blocks.len(),
            blocks,
            "literal numeric calls must not emit temporary bytecode"
        );
    }
}
