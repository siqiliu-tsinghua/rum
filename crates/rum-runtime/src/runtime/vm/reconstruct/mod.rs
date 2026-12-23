//! The cursor retains the pattern bindings and unfinished work at a guest call.
//! Intermediate values, including evaluated children of a pending rebuild,
//! occupy the caller's operand stack.
use self::choices::Branches;
use super::error;
use super::feedback::Step;
use super::machine::{pop, take};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::*;
use rum_core::{Atom, Expr, SharedArgs, Symbol};

use crate::runtime::kernel_data::rewrite_data::{DeleteStep, VmDelete};
pub mod library;
use crate::runtime::kernel_data::structure_data::vm_replace_part as part;
mod all_matches;
mod arguments;
mod attributed;
mod choices;
mod collect;
mod definitions;
mod exact;
mod keys;
mod match_positions;
mod matching;
mod optional;
mod partitions;
#[cfg(test)]
pub(in crate::runtime) mod probe;
mod rewrite;

pub const FAMILY: &[&str] = &[
    "ArrayQ",
    "Cases",
    "ConfirmMatch",
    "ConformSchema",
    "Count",
    "DeleteCases",
    "FreeQ",
    "GroupBy",
    "Inner",
    "Lookup",
    "MapAt",
    "MatchQ",
    "MemberQ",
    "MergeNested",
    "Position",
    "Replace",
    "ReplaceAll",
    "ReplaceAllUnheld",
    "ReplaceAt",
    "ReplaceList",
    "ReplacePart",
    "ReplaceRepeated",
    "SchemaErrors",
    "StringCases",
    "StringReplace",
    "SubsetMap",
    "Switch",
];
pub type ArrayPlan = fn(&Expr, bool) -> Option<(usize, Vec<Expr>)>;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Reconstruction {
    base: usize,
    #[cfg(test)]
    pub(super) origin: Option<Symbol>,
    work: Vec<Work>,
    bindings: SymbolExprMap,
    rewrite: Option<Box<rewrite::Rewrite>>,
    matched: bool,
    checked_exact: bool,
    collection: Option<Box<all_matches::Collection>>,
    pub(super) option_scope: Option<OptionValueScope>,
    /// A compound head's application remains pending until lookup misses.
    pub(super) application: Option<Box<super::prepared::Application>>,
    exception: Option<Box<crate::runtime::kernel_data::control_data::VmExceptions>>,
}

#[derive(rum_derive::FrameRootTrace)]
enum Work {
    Start(Symbol, SharedArgs),
    Scan(Box<definitions::Scan>),
    Matched(Box<definitions::Matched>),
    DefinitionResult,
    Collect(Box<collect::Collect>),
    Rewrite(rewrite::Task),
    Delete(Box<VmDelete>),
    Part(Box<part::Part>, bool),
    Library(Box<dyn library::Cursor>, bool),
    Eval(Expr),
    EvalGuard(Expr),
    Prepare(Expr),
    PrepareChild(Expr),
    Build(usize),
    /// A pattern parent has consumed the head and every prepared child.
    /// Only the application (not a second argument pass) is outstanding.
    PreparedResult(usize),
    MatchPrepared(bool),
    Match(matching::Test),
    Boolean,
    ConfirmValue(SharedArgs),
    ConfirmMatched(SharedArgs, Expr),
    ConfirmInfo(SharedArgs),
    SwitchSubject(SharedArgs),
    SwitchChoice(SharedArgs, Expr, usize),
    ArrayLeaves(Option<Expr>, SharedArgs, usize),
}

impl Reconstruction {
    pub(super) fn new(name: Symbol, args: SharedArgs, base: usize) -> Self {
        Self::with_work(Work::Start(name, args), base)
    }

    const INITIAL_WORK_CAPACITY: usize = 4;

    fn with_work(work: Work, base: usize) -> Self {
        Self {
            base,
            #[cfg(test)]
            origin: match &work {
                Work::Start(name, _) => Some(*name),
                _ => None,
            },
            work: {
                let mut work_vec = Vec::with_capacity(Self::INITIAL_WORK_CAPACITY);
                work_vec.push(work);
                work_vec
            },
            bindings: SymbolExprMap::default(),
            rewrite: None,
            matched: false,
            checked_exact: false,
            collection: None,
            option_scope: None,
            application: None,
            exception: None,
        }
    }

    pub(super) fn exception(
        s: &Session,
        pattern: Expr,
        value: Expr,
        continuation: crate::runtime::kernel_data::control_data::VmExceptions,
        base: usize,
    ) -> Self {
        let mut frame = Self {
            base,
            #[cfg(test)]
            origin: None,
            work: Vec::new(),
            bindings: Default::default(),
            rewrite: None,
            matched: false,
            checked_exact: false,
            collection: None,
            option_scope: None,
            application: None,
            exception: Some(Box::new(continuation)),
        };
        frame.begin_match(s, &pattern, value);
        frame
    }

    pub(super) fn finish_exception(
        &mut self,
        s: &mut Session,
        value: &Expr,
    ) -> Option<Result<super::scope::Next, EvalError>> {
        self.exception
            .take()
            .map(|c| c.matched(s, std::mem::take(&mut self.bindings), value.clone()))
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.work.capacity(), size_of::<Work>());
        v.visit_vm_capacity(self.bindings.capacity(), size_of::<(Symbol, Expr)>());
        if let Some(collection) = &self.collection {
            collection.visit_capacity(v);
        }
        if let Some(scope) = &self.option_scope {
            v.visit_vm_capacity(
                scope.explicit().capacity(),
                size_of::<crate::runtime::options::SymbolOptionEntry>(),
            );
        }
        if self.application.is_some() {
            v.visit_vm_capacity(1, size_of::<super::prepared::Application>());
        }
        if let Some(e) = &self.exception {
            e.visit_capacity(v);
        }
        if let Some(r) = &self.rewrite {
            r.visit_capacity(v);
        }
        for work in &self.work {
            match work {
                Work::Start(_, args)
                | Work::ConfirmValue(args)
                | Work::ConfirmMatched(args, _)
                | Work::ConfirmInfo(args)
                | Work::SwitchSubject(args)
                | Work::SwitchChoice(args, _, _)
                | Work::ArrayLeaves(_, args, _) => super::resources::visit_args(args, v),
                Work::Scan(scan) => scan.visit_capacity(v),
                Work::Matched(matched) => matched.visit_capacity(v),
                _ => (),
            }
            if let Work::Library(cursor, _) = work {
                library::visit(cursor.as_ref(), v);
            }
            if let Work::Rewrite(t) = work {
                t.visit_capacity(v);
            }
            if let Work::Part(p, _) = work {
                p.visit_capacity(v);
            }
            if let Work::Delete(d) = work {
                d.visit_capacity(v);
            }
            if let Work::Collect(c) = work {
                c.visit_capacity(v);
            }
            if let Work::Match(test) = work {
                test.visit_capacity(v);
            }
        }
    }

    pub(super) fn resuming_prepared_call(&self) -> bool {
        matches!(self.work.last(), Some(Work::PreparedResult(_)))
    }

    #[cfg(test)]
    pub(super) fn advance(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        program: &super::bytecode::Program,
    ) -> Result<Step, EvalError> {
        self.advance_turn::<false>(s, values, &mut None, &mut [], program, None)
    }

    #[inline(always)]
    pub(super) fn advance_turn<const TRACKED: bool>(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        state: &mut Option<Box<super::machine::State>>,
        parents: &mut [super::frames::Frame],
        program: &super::bytecode::Program,
        profile: Option<super::profile::Turn<'_>>,
    ) -> Result<Step, EvalError> {
        // Finish resident turns where their work item sits instead of moving
        // a 368-byte item. A decline leaves the item for ordinary dispatch.
        enum InPlace {
            Leaf(bool),
            Boolean,
            Walking,
        }
        let in_place = match self.work.last() {
            Some(Work::Match(matching::Test::Node(MatcherNode::Exact(pattern), value))) => {
                Some(InPlace::Leaf(if self.checked_exact {
                    exact::checked_equal(s, pattern, value)?
                } else {
                    pattern == value
                }))
            }
            Some(Work::Match(matching::Test::Node(
                MatcherNode::Blank { head_constraint },
                value,
            ))) => Some(InPlace::Leaf(match_blank(head_constraint.as_ref(), value))),
            Some(Work::Boolean) => Some(InPlace::Boolean),
            Some(Work::Collect(c)) if matches!(c.as_ref(), collect::Collect::Walking(_)) => {
                Some(InPlace::Walking)
            }
            Some(Work::Rewrite(rewrite::Task::Visit(_, 1) | rewrite::Task::Scan(_, 1, 0 | 1)))
                if self
                    .rewrite
                    .as_deref()
                    .is_some_and(rewrite::Rewrite::admits_resident_leaf) =>
            {
                if self.resident_leaf_turn(s, program) {
                    return Ok(Step::Continue);
                }
                None
            }
            _ => None,
        };
        match in_place {
            Some(InPlace::Leaf(verdict)) => {
                #[cfg(test)]
                probe::note_in_place_leaf();
                if self.matched {
                    self.matched = verdict;
                }
                let len = self.work.len() - 1;
                self.work.truncate(len);
                return Ok(Step::Continue);
            }
            Some(InPlace::Boolean) => {
                #[cfg(test)]
                probe::note_in_place_boolean();
                let len = self.work.len() - 1;
                self.work.truncate(len);
                self.finish_match(values);
                return Ok(Step::Continue);
            }
            Some(InPlace::Walking) => {
                #[cfg(test)]
                probe::note_resident_collect();
                self.walk_collect::<TRACKED>(s, values, program, state, parents.len() + 1)?;
                return Ok(Step::Continue);
            }
            None => {}
        }
        let Some(work) = self.work.pop() else {
            if values.len().checked_sub(self.base) != Some(1) {
                return Err(error("invalid reconstruction result slot"));
            }
            return Ok(Step::Return(pop(values, self.base)?));
        };
        match work {
            Work::Scan(scan) => {
                return self.scan(s, scan, state, parents.len() + 1, values, program, profile);
            }
            Work::Matched(matched) => {
                return self
                    .matched_definition(s, *matched, values, state, parents, program, profile);
            }
            Work::DefinitionResult => {
                if let Some(p) = profile {
                    p.finish_definition()
                }
            }
            Work::Library(cursor, waiting) => {
                let value = library::cursor_answer(values, self.base, waiting)?;
                #[cfg(test)]
                if let Some(name) = self.origin {
                    s.vm_issue_event(name, super::oracle::Event::DriverCallback)?;
                }
                let next = cursor.advance(s, value)?;
                return Ok(self.library_step(next, values));
            }
            Work::Part(p, waiting) => {
                let answer = library::cursor_answer(values, self.base, waiting)?;
                let step = p.advance(s, answer, &mut self.bindings)?;
                self.part_step(s, step, values);
            }
            Work::Delete(mut d) => {
                let fast_blank = crate::runtime::vm::guest::unobserved(program, s);
                if fast_blank && !d.waiting() {
                    if let Some(blank) = matching::PreparedBlank::new(s, d.pattern()) {
                        match d.step_blank(s, |value| blank.matches(value))? {
                            DeleteStep::Complete(expr) => values.push(expr),
                            DeleteStep::Match(p, expr) => {
                                self.work.push(Work::Delete(d));
                                self.begin_match(s, &p, expr);
                            }
                        }
                        return Ok(Step::Continue);
                    }
                }
                let mut matched =
                    d.waiting() && is_system_symbol_name(&pop(values, self.base)?, "True");
                let mut prepared: Option<Option<matching::PreparedBlank>> = None;
                loop {
                    match d.step(s, matched)? {
                        DeleteStep::Complete(expr) => {
                            values.push(expr);
                            break;
                        }
                        DeleteStep::Match(p, expr) => {
                            if fast_blank {
                                let cached = prepared
                                    .get_or_insert_with(|| matching::PreparedBlank::new(s, &p));
                                if let Some(blank) = cached {
                                    if let Some(verdict) = blank.matches(&expr) {
                                        matched = verdict;
                                        continue;
                                    }
                                }
                            }
                            self.work.push(Work::Delete(d));
                            self.begin_match(s, &p, expr);
                            break;
                        }
                    }
                }
            }
            Work::Rewrite(t) => self.rewrite_step(s, t, values, program)?,
            Work::Collect(c) => self.collect(s, *c, values)?,
            Work::Start(name, args) => return self.start(s, name, args, values, program),
            Work::Eval(expr) => return Ok(Step::Evaluate(expr)),
            Work::EvalGuard(expr) => {
                if program.may_select {
                    self.observe_condition(state, parents, program, &expr);
                }
                return Ok(Step::Evaluate(expr));
            }
            // Only an outer HoldPattern is a transparent pattern inlet.
            // Nested pattern syntax is selected on the raw child, before
            // ordinary head evaluation can replace names inside its binder.
            Work::Prepare(expr) => {
                if let Some(Work::MatchPrepared(eligible @ true)) = self.work.last_mut() {
                    // The raw pattern is still a non-System symbol applied
                    // to small integers, never HoldPattern or a binder. The
                    // subject could have rebound its head or armed observers.
                    *eligible = match &expr {
                        Expr::Call { head, .. } => exact::plain_head(s, head),
                        Expr::Atom(_) => false,
                    };
                    if *eligible && exact::unobserved(s, program) {
                        return exact::issue_operand(s, &mut self.work, expr);
                    }
                }
                self.prepare(s, expr, true, values)?;
            }
            Work::PrepareChild(expr) => self.prepare(s, expr, false, values)?,
            Work::Build(n) => {
                let args = take(values, self.base, n)?;
                let head = pop(values, self.base)?;
                if !s.has_up_value_definitions && exact::plain_head(s, &head) {
                    values.push(Expr::call(head, args));
                } else {
                    let attrs = s.call_preparation_metadata(&head).attributes();
                    let args = s.normalize_call_args_shared(&head, args.into(), attrs);
                    self.work.push(Work::PreparedResult(values.len()));
                    return Ok(Step::Evaluate(Expr::call_with_shared_args(head, args)));
                }
            }
            Work::PreparedResult(base) => {
                if values.len().checked_sub(base) != Some(1) {
                    return Err(error("invalid prepared pattern result slot"));
                }
            }
            Work::MatchPrepared(raw_exact) => {
                let pattern = pop(values, self.base)?;
                let value = pop(values, self.base)?;
                // A preparation observer can change the limits after the
                // machine's stack check. In that case re-enter for Return.
                let checked_limits = exact::stack_limits(s);
                #[cfg(test)]
                probe::exact::prepared(s, raw_exact);
                if raw_exact && exact::prepared(s, program, &pattern, &value) {
                    self.checked_exact = true;
                    #[cfg(test)]
                    probe::exact::issued(s, true);
                    let value = if exact::plain_call_atom_args(&value) {
                        value
                    } else {
                        s.normalize_match_expr(&value)
                    };
                    crate::runtime::vm::resources::poll_guest(s)?;
                    let matched = exact::checked_equal(s, &pattern, &value)?;
                    crate::runtime::vm::resources::poll_guest(s)?;
                    #[cfg(test)]
                    probe::end_exact_observation();
                    let answer = boolean(matched);
                    let joined = if self.work.is_empty()
                        && values.len() == self.base
                        && exact::stack_limits(s) == checked_limits
                    {
                        exact::join_next(s)
                    } else {
                        Ok(false)
                    };
                    return match joined {
                        Ok(true) => Ok(Step::Return(answer)),
                        pending => {
                            // A stop at Return sees the completed Boolean.
                            values.push(answer);
                            pending?;
                            Ok(Step::Continue)
                        }
                    };
                }
                self.begin_match(s, &pattern, value);
                #[cfg(test)]
                probe::exact::issued(s, self.checked_exact);
            }
            Work::Match(test) => self.test(s, test, values)?,
            Work::Boolean => self.finish_match(values),
            Work::ConfirmValue(args) => {
                let value = pop(values, self.base)?;
                let pattern = args[1].clone();
                self.work.push(Work::ConfirmMatched(args, value.clone()));
                self.begin_match(s, &pattern, value);
            }
            Work::ConfirmMatched(args, value) => {
                if is_system_symbol_name(&pop(values, self.base)?, "True") {
                    values.push(value);
                } else if let Some(info) = Session::vm_confirm_match_info(&args) {
                    self.work.push(Work::ConfirmInfo(args));
                    return Ok(Step::Evaluate(info));
                } else {
                    values.push(s.vm_confirm_match_failure(&args, None)?);
                }
            }
            Work::ConfirmInfo(args) => {
                let info = pop(values, self.base)?;
                values.push(s.vm_confirm_match_failure(&args, Some(info))?);
            }
            Work::SwitchSubject(args) => {
                let value = pop(values, self.base)?;
                #[cfg(feature = "test-continuation-slots")]
                {
                    use super::oracle::local_reader;
                    local_reader::consumed(local_reader::Reader::Switch(
                        self.base,
                        self.work.len(),
                    ));
                }
                self.switch(s, args, value, 1, values);
            }
            Work::SwitchChoice(args, subject, index) => {
                if is_system_symbol_name(&pop(values, self.base)?, "True") {
                    self.work.push(Work::Eval(args[index + 1].clone()));
                } else {
                    self.switch(s, args, subject, index + 2, values);
                }
            }
            Work::ArrayLeaves(test, leaves, i) => {
                #[cfg(feature = "test-continuation-slots")]
                if i == 0 && values.len() > self.base {
                    use super::oracle::local_reader;
                    local_reader::consumed(local_reader::Reader::ArrayRank(
                        self.base,
                        self.work.len(),
                    ));
                }
                if !is_system_symbol_name(&pop(values, self.base)?, "True") {
                    values.push(boolean(false));
                } else if let (Some(f), Some(leaf)) = (&test, leaves.get(i)) {
                    if i >= s.resource_limits.iteration_work_limit {
                        return Err(EvalError::IterationWorkLimitExceeded {
                            limit: s.resource_limits.iteration_work_limit,
                        });
                    }
                    let call = Expr::call(f.clone(), vec![leaf.clone()]);
                    self.work.push(Work::ArrayLeaves(test, leaves, i + 1));
                    return Ok(Step::Evaluate(call));
                } else {
                    values.push(boolean(true));
                }
            }
        }
        Ok(Step::Continue)
    }

    fn start(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        values: &mut Vec<Expr>,
        program: &super::bytecode::Program,
    ) -> Result<Step, EvalError> {
        if name.is_system_name("MatchQ") && args.len() == 2 && exact::raw(s, program, &args[1]) {
            let mut parts = args.into_vec();
            let pattern = parts.pop().expect("MatchQ pattern argument");
            let value = parts.pop().expect("MatchQ value argument");
            self.work.push(Work::MatchPrepared(true));
            self.work.push(Work::Prepare(pattern));
            return exact::issue_operand(s, &mut self.work, value);
        }
        match (name.name(), args.as_ref()) {
            ("Cases" | "Count" | "DeleteCases" | "FreeQ" | "MemberQ" | "Position", _) => {
                self.collection(name, args, s, values)
            }
            (
                "Replace" | "ReplaceList" | "ReplaceAt" | "ReplaceAll" | "ReplaceAllUnheld"
                | "ReplaceRepeated",
                _,
            ) => self.start_rewrite(s, name, args, values)?,
            ("ReplacePart", _) => {
                let step = part::Part::start(s, &args)?;
                self.part_step(s, step, values);
            }
            ("ConfirmMatch", [value, _, ..]) if args.len() <= 4 => {
                let value = value.clone();
                self.work.push(Work::ConfirmValue(args));
                self.work.push(Work::Eval(value));
            }
            ("ConfirmMatch", _) => {
                values.push(s.invalid_call_with_arg_range("ConfirmMatch", &args, 2, 4))
            }
            ("Switch", [subject, ..]) if args.len() >= 3 && args.len() % 2 == 1 => {
                let subject = subject.clone();
                self.work.push(Work::SwitchSubject(args));
                self.work.push(Work::Eval(subject));
            }
            ("Switch", _) => values.push(s.invalid_call_with_arg_form(
                "Switch",
                &args,
                "expected an expression followed by one or more form/value pairs",
            )),
            ("MatchQ", [value, pattern]) => {
                let raw_exact = exact::raw(s, program, pattern);
                if !raw_exact {
                    if let Some(invalid) = first_invalid_repeated_bounds(pattern) {
                        s.push_message(invalid.symbol, "range", format!(
                            "{} is not a valid repetition bound specification; expected n, {{n}}, or {{min, max}} with 0 <= min <= max, where max may be Infinity.",
                            invalid.spec
                        ));
                        values.push(Expr::call_with_shared_args(system_expr("MatchQ"), args));
                        return Ok(Step::Continue);
                    }
                }
                self.work.push(Work::MatchPrepared(raw_exact));
                self.work.push(Work::Prepare(pattern.clone()));
                self.work.push(Work::Eval(value.clone()));
            }
            ("MatchQ", [_]) => values.push(s.invalid_call("MatchQ", &args)),
            ("MatchQ", _) => values.push(s.invalid_call_with_exact_arg_count("MatchQ", &args, 2)),
            ("ArrayQ", [array, ..]) if args.len() <= 3 => {
                let plan = s
                    .engine
                    .array_plan
                    .ok_or_else(|| error("missing stdlib ArrayQ plan"))?;
                #[cfg(test)]
                s.vm_issue_event(name, super::oracle::Event::DriverCallback)?;
                match (plan(array, args.len() == 3), args.get(1)) {
                    (None, _) => values.push(boolean(false)),
                    (Some(_), None) => values.push(boolean(true)),
                    (Some((rank, leaves)), Some(pattern)) => {
                        self.work
                            .push(Work::ArrayLeaves(args.get(2).cloned(), leaves.into(), 0));
                        self.work.push(Work::MatchPrepared(false));
                        self.work.push(Work::Prepare(pattern.clone()));
                        values.push(Expr::integer(rank.into()));
                    }
                }
            }
            ("ArrayQ", _) => values.push(s.invalid_call_with_arg_range("ArrayQ", &args, 1, 3)),
            _ => {
                let driver = library::driver(s, name)
                    .ok_or_else(|| error("missing stdlib reconstruction driver"))?;
                #[cfg(test)]
                s.vm_issue_event(name, super::oracle::Event::DriverCallback)?;
                let next = driver(s, name, args)?;
                match self.library_step(next, values) {
                    Step::Continue => (),
                    Step::Evaluate(expr) => self.work.push(Work::Eval(expr)),
                    Step::Return(value) => values.push(value),
                }
            }
        }
        Ok(Step::Continue)
    }

    fn part_step(&mut self, s: &Session, step: part::Step, values: &mut Vec<Expr>) {
        match step {
            part::Step::Done(value) => values.push(value),
            part::Step::Continue(p) => self.work.push(Work::Part(p, false)),
            part::Step::Prepare(expr, p) => {
                self.work.push(Work::Part(p, true));
                self.work.push(Work::Prepare(expr));
            }
            part::Step::Guard(expr, scope, p) => {
                self.option_scope = scope;
                self.work.push(Work::Part(p, true));
                self.work.push(Work::Eval(expr));
            }
            part::Step::Match(pattern, value, p) => {
                self.work.push(Work::Part(p, true));
                self.begin_match(s, &pattern, value);
            }
        }
    }

    fn library_step(&mut self, next: library::Next, values: &mut Vec<Expr>) -> Step {
        match next {
            library::Next::Done(value) => values.push(value),
            library::Next::Tail(expr) => return Step::Evaluate(expr),
            library::Next::Call(expr, cursor) => {
                self.work.push(Work::Library(cursor, true));
                return Step::Evaluate(expr);
            }
            library::Next::Run(cursor) => self.work.push(Work::Library(cursor, false)),
        }
        Step::Continue
    }

    fn switch(
        &mut self,
        s: &Session,
        args: SharedArgs,
        subject: Expr,
        index: usize,
        values: &mut Vec<Expr>,
    ) {
        let Some(pattern) = args.get(index).cloned() else {
            let mut parts = args.to_vec();
            parts[0] = subject;
            values.push(Expr::call(system_expr("Switch"), parts));
            return;
        };
        self.work
            .push(Work::SwitchChoice(args, subject.clone(), index));
        self.begin_match(s, &pattern, subject);
    }

    fn prepare(
        &mut self,
        s: &Session,
        expr: Expr,
        inlet: bool,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        // Strip only a matcher inlet's outer HoldPattern. An ordinary
        // expression exposed by that wrapper still has its own hold rules.
        let raw = if inlet {
            strip_hold_pattern(&expr)
        } else {
            &expr
        };
        if let Expr::Call { head, args } = raw {
            if matcher_pattern_head(head)
                .is_some_and(|kind| kind != MatcherPatternHead::OptionsPattern)
            {
                values.push(expr);
                return Ok(());
            }
            // A wrapped literal group keeps its per-child observation
            // boundaries. An active head or argument cannot use that shortcut:
            // unless there is real pattern syntax, evaluate the whole call.
            let wrapped_data = !std::ptr::eq(raw, &expr)
                && exact::plain_head(s, head)
                && !s.has_up_value_definitions
                && args
                    .iter()
                    .all(crate::runtime::expr_is_self_evaluating_atom);
            let flat_atom_call = matches!(head.as_ref(), Expr::Atom(_))
                && matcher_pattern_head(head).is_none()
                && args.iter().all(|arg| matches!(arg, Expr::Atom(_)));
            if wrapped_data
                || (!flat_atom_call && crate::runtime::definitions::vm_contains_pattern(raw))
            {
                self.work.push(Work::Build(args.len()));
                for arg in args.iter().rev() {
                    self.work.push(Work::PrepareChild(arg.clone()));
                }
                self.work.push(Work::PrepareChild(head.as_ref().clone()));
                return Ok(());
            }
        }
        self.work.push(Work::Eval(raw.clone()));
        Ok(())
    }
}

pub(in crate::runtime::vm) fn boolean(value: bool) -> Expr {
    // Every reconstruction scan delivers True or False through this site.
    // The interned symbol handles are process-stable, so resolve each
    // polarity once instead of taking the canonical-symbol map on every
    // delivery.
    static TRUE: std::sync::OnceLock<Symbol> = std::sync::OnceLock::new();
    static FALSE: std::sync::OnceLock<Symbol> = std::sync::OnceLock::new();
    let (cell, name) = if value {
        (&TRUE, "True")
    } else {
        (&FALSE, "False")
    };
    Expr::Atom(Atom::Symbol(*cell.get_or_init(|| Symbol::system(name))))
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn the_work_item_keeps_its_accounted_size() {
        // 2026-12-15 D1: large Work payloads are boxed; Walking keeps 368.
        assert_eq!(size_of::<Work>(), 96);
        assert_eq!(size_of::<collect::Walking>(), 368);
    }
}

#[cfg(feature = "test-continuation-slots")]
impl Reconstruction {
    pub(super) fn pending_local_reader(&self) -> Option<super::oracle::local_reader::Reader> {
        use super::oracle::local_reader::Reader;
        self.work
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, work)| match work {
                Work::SwitchSubject(_) => Some(Reader::Switch(self.base, index)),
                Work::ArrayLeaves(_, _, 0) => Some(Reader::ArrayRank(self.base, index)),
                _ => None,
            })
    }
}
