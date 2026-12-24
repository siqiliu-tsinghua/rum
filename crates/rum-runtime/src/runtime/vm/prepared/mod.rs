//! One pending target operation. Local work and child results live on explicit
//! stacks. Only Eval transfers control to guest bytecode.
use super::dispatch::{admitted_symbol, dispatch};
use super::error;
use super::feedback::Step;
use super::guest::plan_argument;
use super::machine::{pop, take};
use super::profile::{End, Turn};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::profiling::logical::PhaseKey as Phase;
use crate::runtime::{
    AttributeSet, BuiltinDispatch, CallArgumentMode, EvalError, EvaluatedPartSelectors,
    PreparedDefinitionLhs, Session, call_items_with_head, expr_as_symbol, is_system_symbol_name,
    system_expr,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};

mod application;
pub(super) use application::Application;
mod assignments;
mod lhs;
mod literal;

pub const FAMILY: &[&str] = &[
    "AddTo",
    "AppendTo",
    "ApplyTo",
    "AssociateTo",
    "Decrement",
    "DivideBy",
    "Increment",
    "KeyDropFrom",
    "NormalizeRules",
    "PreDecrement",
    "PreIncrement",
    "PrependTo",
    "Rule",
    "RuleDelayed",
    "Set",
    "SetDelayed",
    "SubtractFrom",
    "TagSet",
    "TagSetDelayed",
    "TagUnset",
    "TimesBy",
    "Unset",
    "UpSet",
    "UpSetDelayed",
];

/// The stdlib owns association mutation semantics. Each entry here is a
/// synchronous stage with all its guest operands already on the VM.
pub enum AssociationStage {
    Validate,
    BeforeRead(PreparedDefinitionLhs),
    Store(PreparedDefinitionLhs, Expr),
    Part(Symbol, EvaluatedPartSelectors),
}
pub type AssociationDriver =
    fn(&mut Session, Symbol, &SharedArgs, AssociationStage) -> Result<Option<Expr>, EvalError>;

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Visit {
    Literal,
    Eval,
    DefinitionOperand,
    Definition,
    Pattern,
    Raw,
    Rule,
    StructuralRule,
}

#[derive(rum_derive::FrameRootTrace)]
enum Selection {
    AssociationCall,
    Part(Option<crate::runtime::AssociationPartAdmission>),
}

#[derive(rum_derive::FrameRootTrace)]
enum Work {
    Visit(Expr, Visit),
    /// Evaluate a definition's head before inspecting its attributes.
    DefinitionArgs(SharedArgs),
    RecoverCycle(Symbol, usize),
    Build(usize),
    Normalize(Expr, SharedArgs, AttributeSet, bool),
    Dispatch(Symbol),
    Run(Symbol, SharedArgs),
    Set(Expr),
    Assign(Expr, Expr),
    TableEntry(Box<crate::runtime::definitions::VmValueTable>),
    Discard,
    Commit(Symbol, SharedArgs, Option<Symbol>),
    FinishRule(Symbol, Expr),
    RuleValue(Expr),
    NormalizeRules(Expr),
    SetPart(Symbol, SharedArgs, Selection, Expr),
    Update(Symbol, SharedArgs, Option<(Symbol, usize)>),
    StoreUpdate(Box<crate::runtime::definitions::VmHeldUpdate>),
    AssociationPart(Symbol, SharedArgs, Symbol, usize),
    ReadAssociation(Symbol, SharedArgs),
    StoreAssociation(Symbol, SharedArgs, Box<PreparedDefinitionLhs>),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Prepared {
    base: usize,
    work: Vec<Work>,
    /// Starts only when argument preparation has finished and admission succeeded.
    #[cfg(test)]
    pub(super) listener: Option<super::oracle::Key>,
    pub(super) original: Option<Expr>,
    pub(super) apply: Option<Box<Application>>,
}

impl Prepared {
    pub(in crate::runtime::vm) fn new(
        s: &Session,
        name: Symbol,
        args: SharedArgs,
        base: usize,
    ) -> Self {
        let mut frame = Self {
            base,
            work: Vec::new(),
            original: None,
            apply: None,
            #[cfg(test)]
            listener: None,
        };
        if s.builtin_dispatch_spec_for_symbol(&name)
            .is_some_and(|spec| spec.dispatch == BuiltinDispatch::Ordinary)
        {
            frame.work.push(Work::Dispatch(name));
            frame.arguments(
                Expr::Atom(Atom::Symbol(name)),
                args,
                s.attribute_set_for_symbol(&name),
                false,
            );
        } else {
            frame.work.push(Work::Run(name, args));
        }
        frame
    }

    pub(in crate::runtime::vm) fn application(
        head: Expr,
        args: SharedArgs,
        application: Application,
        base: usize,
    ) -> Self {
        let attrs = application.attrs;
        let mut frame = Self {
            base,
            work: Vec::new(),
            original: None,
            apply: Some(Box::new(application)),
            #[cfg(test)]
            listener: None,
        };
        // No escape, splice or normalization can change a single scalar
        // literal. Retain the same guarded owner and the real Apply turn.
        if matches!(args.as_ref(), [a] if crate::runtime::expr_is_self_evaluating_atom(a)) {
            frame.work.push(Work::Visit(
                Expr::call_with_shared_args(head, args),
                Visit::Literal,
            ));
        } else {
            frame.arguments(head, args, attrs, false);
        }
        frame
    }

    pub(super) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        visitor.visit_vm_capacity(1, size_of::<Self>());
        visitor.visit_vm_capacity(self.work.capacity(), size_of::<Work>());
        if self.apply.is_some() {
            visitor.visit_vm_capacity(1, size_of::<Application>());
        }
        for work in &self.work {
            if let Work::TableEntry(table) = work {
                table.visit_capacity(visitor);
            }
            if let Work::StoreUpdate(store) = work {
                store.visit_capacity(visitor);
            }
        }
    }

    /// Only a store awaiting its read consumes the plan before frame return.
    /// A nested active operand in this same frame is still raw guest work.
    pub(super) fn forward<'a>(
        &self,
        state: &'a mut Option<Box<super::machine::State>>,
        depth: usize,
        values: &[Expr],
    ) -> Option<super::machine::settled::HeldUpdate<'a>> {
        use super::machine::settled;
        match self.work.as_slice() {
            [
                Work::Normalize(..),
                ..,
                Work::Visit(_, Visit::Eval | Visit::Literal),
            ] if self.apply.is_some() => {
                settled::visit(state, depth, values.len() - self.base, values.len());
            }
            [
                ..,
                Work::Set(_) | Work::RuleValue(_),
                Work::Visit(_, Visit::Eval),
            ] => {
                settled::visit(state, depth, 1, values.len());
            }
            [Work::Normalize(_, _, attrs, _)] if self.apply.is_some() => {
                settled::pack(
                    state,
                    self.base,
                    &values[self.base..],
                    false,
                    !attrs.sequence_hold(),
                );
            }
            // HoldFirst prepares the RHS before any selector. Preserve its
            // occurrence through binding substitution and Sequence splicing.
            [
                Work::Dispatch(name),
                Work::Normalize(_, raw, attrs, _),
                tail @ ..,
            ] if matches!(
                name.name(),
                "AddTo"
                    | "SubtractFrom"
                    | "TimesBy"
                    | "DivideBy"
                    | "ApplyTo"
                    | "AppendTo"
                    | "PrependTo"
            ) && matches!(raw.as_ref(), [Expr::Call {head, ..}, _] if is_system_symbol_name(head,"Part")) =>
            {
                if matches!(tail, [.., Work::Visit(_, Visit::Eval)]) {
                    settled::visit(state, depth, values.len() - self.base, values.len());
                } else if tail.is_empty() {
                    settled::pack(
                        state,
                        self.base,
                        &values[self.base..],
                        false,
                        !attrs.sequence_hold(),
                    );
                    settled::to_scan(state, depth, self.base);
                }
            }
            [Work::Update(_, _, Some(_))] => {
                settled::discard(state, self.base);
                settled::visit(state, depth, 1, self.base);
                settled::save_result(state, depth, self.base);
                return settled::HeldUpdate::new(state, depth, self.base);
            }
            [Work::StoreUpdate(store)] if store.is_part() => {
                return settled::HeldUpdate::new(state, depth, self.base);
            }
            [.., Work::RuleValue(_)] => settled::child(state, self.base, 1),
            [.., Work::Discard | Work::FinishRule(..)] => settled::discard(state, self.base),
            [Work::Set(lhs)]
                if expr_as_symbol(lhs).is_none() && matches!(lhs, Expr::Call { .. }) =>
            {
                settled::save_result(state, depth, self.base);
            }
            [Work::SetPart(..)] => settled::discard(state, self.base),
            // The RHS can outlive selector evaluation, a destructuring
            // walk or the preparation and commit of a definition's LHS.
            // Transfer it only on the final delivery, never to the store.
            [] => settled::take_result(state, depth, self.base),
            _ => (),
        }
        None
    }

    pub(super) fn take_read(&mut self) -> Option<Box<Application>> {
        if matches!(self.work.last(), Some(Work::StoreAssociation(..))) {
            self.apply.take()
        } else {
            None
        }
    }

    pub(super) fn advance(
        &mut self,
        updates: Option<super::machine::settled::HeldUpdate<'_>>,
        s: &mut Session,
        values: &mut Vec<Expr>,
        mut profile: Option<Turn<'_>>,
    ) -> Result<Step, EvalError> {
        if let Some(p) = &mut profile {
            p.work(self.work.len());
        }
        let Some(work) = self.work.pop() else {
            if values.len().checked_sub(self.base) != Some(1) {
                return Err(error("invalid prepared target result slot"));
            }
            return Ok(Step::Return(pop(values, self.base)?));
        };
        match work {
            Work::RecoverCycle(..) => (),
            Work::Visit(expr, mode @ (Visit::Eval | Visit::DefinitionOperand)) => {
                if let Some(p) = &mut profile {
                    if self.apply.is_some() && matches!(mode, Visit::Eval) {
                        p.phase(
                            s,
                            End::Work(self.work.len()),
                            Phase::PrepareArgumentsEvaluateArg,
                        );
                    }
                }
                if crate::runtime::expr_is_self_evaluating_atom(&expr)
                    || expr_as_symbol(&expr)
                        .is_some_and(|sym| s.symbol_is_atom_evaluation_stable(sym))
                {
                    values.push(expr);
                } else {
                    if matches!(mode, Visit::DefinitionOperand) {
                        if let Some(&name) = expr_as_symbol(&expr) {
                            self.work.push(Work::RecoverCycle(name, values.len()));
                        }
                    }
                    return Ok(Step::Evaluate(expr));
                }
            }
            Work::Visit(expr, Visit::Literal) => values.push(expr),
            Work::Visit(expr, mode) => self.visit(s, expr, mode, values)?,
            Work::DefinitionArgs(args) => {
                let head = pop(values, self.base)?;
                let attrs = if matches!(self.work.last(), Some(Work::ReadAssociation(..)))
                    && !expr_as_symbol(&head)
                        .and_then(|n| s.builtin_dispatch_spec_for_symbol(n))
                        .is_some_and(|spec| spec.dispatch == BuiltinDispatch::SpecialForm)
                {
                    let plan = Application::capture(
                        s,
                        &head,
                        #[cfg(test)]
                        None,
                    )?;
                    let attrs = plan.attrs;
                    self.apply = Some(Box::new(plan));
                    attrs
                } else {
                    s.call_preparation_metadata(&head).attributes()
                };
                self.arguments(head, args, attrs, true);
            }
            Work::Build(n) => {
                let args = take(values, self.base, n)?;
                let head = pop(values, self.base)?;
                values.push(Expr::call(head, args));
            }
            Work::Normalize(head, raw, attrs, definition) => {
                let items = take(values, self.base, raw.len())?;
                let slots = raw.iter().enumerate().map(|(i, arg)| {
                    let plan = plan_argument(attrs, i, arg.clone());
                    (plan.mode, plan.allow_sequence_splice)
                });
                let read = matches!(self.work.last(), Some(Work::ReadAssociation(..)));
                let application = self.apply.as_mut().filter(|_| !definition || read);
                let (args, restore) =
                    s.pack_arguments(&head, attrs, items, slots, application.is_some())?;
                if let Some(app) = application {
                    app.restore = restore;
                }
                let call = Expr::call_with_shared_args(head, args);
                values.push(if definition && !read {
                    s.normalize_definition_identity_for_matching(&call, attrs)
                } else {
                    call
                });
            }
            Work::Dispatch(name) => {
                let Expr::Call { args, .. } = pop(values, self.base)? else {
                    return Err(error("invalid prepared argument list"));
                };
                self.start(s, values, name, args, profile)?;
            }
            Work::Run(name, args) => self.start(s, values, name, args, profile)?,
            Work::Discard => {
                pop(values, self.base)?;
            }
            other => return self.finish_turn(s, values, other, profile, updates),
        }
        Ok(Step::Continue)
    }

    pub(in crate::runtime::vm) fn recover_cycle(
        &mut self,
        err: &EvalError,
        values: &mut Vec<Expr>,
    ) -> bool {
        let (Some(Work::RecoverCycle(name, slot)), EvalError::EvaluationCycleDetected { expr }) =
            (self.work.last(), err)
        else {
            return false;
        };
        let source = Expr::Atom(Atom::Symbol(*name));
        if &source.to_string() != expr {
            return false;
        }
        values.truncate(*slot);
        values.push(source);
        self.work.pop();
        true
    }

    fn eval(&mut self, expr: Expr) {
        self.work.push(Work::Visit(expr, Visit::Eval));
    }

    fn selectors(&mut self, selectors: &[Expr]) {
        for selector in selectors.iter().rev() {
            self.eval(selector.clone());
        }
    }

    fn start(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        name: Symbol,
        args: SharedArgs,
        mut profile: Option<Turn<'_>>,
    ) -> Result<(), EvalError> {
        if let Err(denied) = admitted_symbol(s, name)? {
            values.push(denied);
            return Ok(());
        }
        #[cfg(test)]
        {
            self.listener = s.vm_event_key(name);
        }
        if let Some(p) = &mut profile {
            p.builtin(s, End::Frame, name, args.len());
        }
        match (name.name(), args.as_ref()) {
            ("Set", [lhs, rhs]) => {
                self.work.push(Work::Set(lhs.clone()));
                if let Some(p) = &mut profile {
                    p.rhs(s, End::Work(self.work.len()));
                }
                self.eval(rhs.clone());
            }
            ("SetDelayed" | "UpSetDelayed" | "UpSet", [lhs, rhs]) => {
                self.definition(name, &args, None, lhs, Some(rhs));
            }
            ("Unset", [lhs]) => self.definition(name, &args, None, lhs, None),
            ("TagSet" | "TagSetDelayed", [tag, lhs, _]) | ("TagUnset", [tag, lhs]) => {
                match s.normalize_tag_target(tag) {
                    Ok(tag)
                        if name.is_system_name("TagUnset")
                            && !s.ensure_symbol_not_protected_for_write("TagUnset", &tag) =>
                    {
                        values.push(system_expr("Null"));
                    }
                    Ok(tag) => self.definition(name, &args, Some(tag), lhs, args.get(2)),
                    Err(e) => {
                        values.push(s.invalid_call_with_arg_form(name.name(), &args, e.message()))
                    }
                }
            }
            ("Rule" | "RuleDelayed", [lhs, rhs]) => {
                self.work.push(Work::FinishRule(name, rhs.clone()));
                self.work.push(Work::Visit(lhs.clone(), Visit::Rule));
            }
            ("NormalizeRules", [rules]) => {
                self.work.push(Work::NormalizeRules(rules.clone()));
                self.eval(rules.clone());
            }
            ("AssociateTo" | "KeyDropFrom", [lhs, _]) => {
                self.association(s, values, name, &args, lhs)?
            }
            ("Increment" | "PreIncrement" | "Decrement" | "PreDecrement", [lhs])
            | (
                "AddTo" | "SubtractFrom" | "DivideBy" | "TimesBy" | "AppendTo" | "PrependTo"
                | "ApplyTo",
                [lhs, _],
            ) => {
                let target = part_target(s, lhs);
                self.work.push(Work::Update(
                    name,
                    args.clone(),
                    target.map(|(owner, selectors)| (owner, selectors.len())),
                ));
                if let Some((_, selectors)) = target {
                    self.selectors(selectors);
                }
            }
            // These handlers check arity before touching a guest operand.
            _ => values.push(dispatch(s, name, args)?),
        }
        Ok(())
    }
}

fn part_target<'a>(s: &Session, lhs: &'a Expr) -> Option<(Symbol, &'a [Expr])> {
    let (owner, selectors) = call_items_with_head(lhs, &system_expr("Part"))?.split_first()?;
    if selectors.is_empty() {
        return None;
    }
    Some((s.normalize_symbol_target_expr(owner, true)?, selectors))
}

fn association_stage(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
    stage: AssociationStage,
) -> Result<Option<Expr>, EvalError> {
    let driver = s
        .engine
        .association
        .ok_or_else(|| error("missing stdlib association driver"))?;
    #[cfg(test)]
    s.vm_issue_event(name, super::oracle::Event::DriverCallback)?;
    driver(s, name, args, stage)
}

pub(in crate::runtime) use lhs::Children;
