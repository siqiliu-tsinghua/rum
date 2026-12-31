//! A scope owns the pending operation after one guest return. Both a normal
//! value and a nonlocal exit arrive at the same phase. Only the machine enters
//! child bytecode, so the scope's locals survive input and instruction pauses.
use super::{error, frames::Frame, machine::Machine};
use crate::runtime::builtins_context_loader::{BeginPackageRollback, vm as loading};
use crate::runtime::kernel_api::{AbandonmentContext, FrameRootTrace, FrameRootVisitor};
use crate::runtime::kernel_data::control_data::vm_iteration;
use crate::runtime::model::OutputMark;
use crate::runtime::session::guest_loading::{FileCursor, GuestFileTransaction, GuestFormScope};
use crate::runtime::suspension::OutputBoundary;
use crate::runtime::*;
use rum_core::{Atom, Expr, SharedArgs, Symbol};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod bindings;
mod control;
mod matches;
mod observe;
pub(in crate::runtime) use matches::pattern;

pub const FAMILY: &[&str] = &[
    "AbortProtect",
    "AbsoluteTiming",
    "Block",
    "BlockRandom",
    "Catch",
    "CatchExceptions",
    "Check",
    "CheckAbort",
    "ConfirmQuiet",
    "DefinePackage",
    "Dialog",
    "Enclose",
    "EvaluationData",
    "MemoryConstrained",
    "Module",
    "Once",
    "OptionValue",
    "Quiet",
    "Reap",
    "RepeatedTiming",
    "Sow",
    "TestReport",
    "TimeConstrained",
    "Timing",
    "Trace",
    "TraceDetail",
    "TracePrint",
    "With",
    "WithCleanup",
];

pub(super) const SUPPORT: &[&str] = &[
    "Assert",
    "ConfirmAssert",
    "ConfirmBy",
    "Style",
    "Abort",
    "Return",
    "Message",
    "MessageName",
    "SeedRandom",
    "RandomInteger",
    "Break",
    "Continue",
    "Pause",
    "Exit",
    "Hold",
    "Begin",
    "Confirm",
    "TestCreate",
    "Failure",
    "Blank",
    "Pattern",
    "PatternTest",
    "Condition",
    "Exception",
    "OptionsPattern",
    "ThrowException",
    "HoldComplete",
    "FailureQ",
    "Unprotect",
    "SetOptions",
    "SetAttributes",
    "File",
    "End",
    "EndPackage",
    "MapIndexed",
    "MapAll",
    "MapThread",
    "KeyMap",
    "KeyValueMap",
    "Attributes",
    "ClearAttributes",
];

pub(super) fn is_status(value: &Expr) -> bool {
    use crate::runtime::kernel_data::control_data::{is_failure_expr, is_success_expr};
    is_failure_expr(value) || is_success_expr(value)
}

pub(super) type Outcome = Result<Expr, EvalError>;
pub(in crate::runtime) enum Next {
    Eval(Expr, Phase),
    IteratorBody(Expr, Box<vm_iteration::Iteration>),
    Load(loading::Request, Box<loading::Loader>),
    OwnValue(Symbol, Expr),
    MatchException(
        Expr,
        Expr,
        Box<crate::runtime::kernel_data::control_data::VmExceptions>,
    ),
    MonitorEventDone,
    Return(Expr),
    GuardedScalar(Symbol, Expr),
    ModuleBody {
        body: Expr,
        symbols: Vec<Symbol>,
        locals: crate::runtime::SymbolExprMap,
        restore: bindings::Restore,
    },
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Scope {
    pub(super) base: usize,
    pub(super) phase: Phase,
    /// A literal child this scope delivers itself: the pending expression is
    /// the same evaluation boundary a literal frame provided, so the pause
    /// point and the stability recheck live in the scope turn. It is taken
    /// only on the delivery turn, after the pause check, so a pause leaves
    /// the frame intact.
    pub(super) pending: Option<Expr>,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Phase {
    Tail,
    RestoredReference,
    AssertFunction(SharedArgs),
    AssertTest(SharedArgs, Option<Expr>),
    EmitMessage(MessageNameKey, SharedArgs),
    Status(Box<crate::runtime::kernel_data::control_data::VmStatus>),
    FunctionResult,
    /// Same return contract; the prepared callback owns the body's observation.
    #[cfg(test)]
    ObservedFunction(super::oracle::Key),
    OwnGuard(Symbol, Expr, SharedArgs, usize),
    Monitor(Box<crate::runtime::debug_tools::VmMonitor>),
    Trial(Expr, super::retirement::Trial),
    #[cfg(any(test, feature = "test-continuation-slots"))]
    ObserveInput(super::oracle::Waiting),
    File(Box<FileCursor>),
    Loader(Box<loading::Loader>),
    SetOptions(Vec<Symbol>, bool, SharedArgs),
    UpdateAttributes(Symbol, SharedArgs, Vec<Symbol>),
    CleanupInit(Expr, Expr),
    CleanupPrimary(Expr),
    CleanupFinish(Box<Outcome>),
    AbortProtect(usize),
    Random(PrngState),
    Dialog,
    Report(Box<crate::runtime::debug_tools::test_report::ReportPhase>),
    Data(Expr, Option<Box<Expr>>, OutputMark, bool, Instant),
    Trace(Box<crate::runtime::debug_tools::VmTrace>),
    Options(Box<crate::runtime::options::VmOptions>),
    PopOptions,
    Catch(Option<Expr>, Option<Expr>),
    CatchForm(Box<EvalError>, Option<Expr>),
    CatchMatch(Box<EvalError>, Option<Expr>),
    CheckAbortDefault(SharedArgs),
    CheckAbortOption(SharedArgs),
    CheckAbortBody(
        Expr,
        crate::runtime::kernel_data::control_data::PropagateAbortsMode,
        usize,
    ),
    CheckAbortFallback(
        crate::runtime::kernel_data::control_data::PropagateAbortsMode,
        bool,
        usize,
    ),
    Confirmation(Box<crate::runtime::kernel_data::control_data::VmConfirmation>),
    Exceptions(Box<crate::runtime::kernel_data::control_data::VmExceptions>),
    Reap,
    ReapGroups(Expr),
    Sow(Box<matches::Sow>),
    Package(
        Arc<crate::runtime::scoping::packages::PackageInstallPlan>,
        usize,
    ),
    Once(String),
    Timing(Expr, usize, Instant, Option<Duration>),
    Limit(Symbol, SharedArgs),
    Time(Option<Instant>, Option<Expr>),
    Memory(Option<usize>, Option<Expr>),
    Bindings(Box<bindings::Bindings>),
    Bound(bindings::Restore),
    Message(
        Symbol,
        Option<Vec<MessageSelector>>,
        OutputMark,
        Option<Box<Expr>>,
    ),
    Loop(super::loops::ConditionalLoop),
    Iterator(Box<vm_iteration::Iteration>),
    ScalarGuard(Symbol, Expr, Box<Expr>),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Retirement {
    #[cfg(test)]
    Observed(super::oracle::Key),
    Monitor,
    MonitorCallbacks,
    Trial(super::retirement::Trial),
    File(GuestFormScope, Arc<GuestFileTransaction>, LoaderTags),
    BeginPackage(BeginPackageRollback),
    Iterator((usize, u8), Option<vm_iteration::Binding>),
    Cleanup(Expr),
    Random(PrngState),
    Abort(usize),
    Time(Option<Instant>),
    Memory(Option<usize>),
    Bindings(bindings::Restore),
    Messages(OutputMark),
    Data(OutputMark, bool),
    Trace(OutputMark, bool),
    Stream(OutputMark),
    OptionScope,
    AbortCheckpoint(usize),
    Reap,
    Package(Arc<crate::runtime::scoping::packages::PackageInstallPlan>),
}

impl Retirement {
    pub(super) fn output_boundary(&self) -> OutputBoundary {
        match self {
            Self::Data(mark, _) => OutputBoundary::all(*mark, *mark, *mark),
            Self::Trace(mark, _) => OutputBoundary::trace(*mark),
            Self::Stream(mark) => OutputBoundary::all(*mark, *mark, *mark),
            Self::Messages(mark) => OutputBoundary::messages(*mark),
            _ => OutputBoundary::default(),
        }
    }

    pub(super) fn restore(&self, c: &mut AbandonmentContext<'_>) {
        match self {
            #[cfg(test)]
            Self::Observed(key) => c.notify_vm_retirement(*key),
            Self::AbortCheckpoint(depth) => c.restore_abort_checkpoint(*depth),
            Self::Reap => c.pop_reap_scope(),
            Self::Trial(trial) => c.restore_vm_trial(trial),
            Self::Monitor => c.pop_monitor_scope(),
            Self::MonitorCallbacks => c.enable_vm_monitor_callbacks(),
            Self::Package(plan) => c.rollback_package_install(plan),
            Self::OptionScope => c.pop_option_value_scope(),
            Self::BeginPackage(rollback) => c.rollback_begin_package_dependency(rollback),
            Self::File(scope, transaction, _) => {
                c.restore_vm_form(scope);
                c.rollback_guest_file(transaction);
            }
            Self::Data(mark, prior) => c.restore_evaluation_data_capture(*mark, *prior),
            Self::Trace(_, prior) => c.restore_trace_capture(*prior),
            Self::Stream(mark) => c.restore_stream_capture(*mark),
            Self::Iterator(budget, binding) => {
                if let Some(binding) = binding {
                    binding.abandon(c);
                }
                c.restore_iteration_product_budget(*budget);
            }
            Self::Cleanup(_) => (),
            Self::Random(state) => c.restore_prng_state(*state),
            Self::Abort(checkpoint) => c.restore_abort_protect_scope(*checkpoint),
            Self::Time(prior) => c.restore_time_deadline(*prior),
            Self::Memory(prior) => c.restore_memory_limit(*prior),
            Self::Bindings(restore) => restore.abandon(c),
            Self::Messages(mark) => c.restore_message_capture(*mark),
        }
    }
}

impl Scope {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        match &self.phase {
            Phase::EmitMessage(key, args) => {
                v.visit_vm_capacity(key.tag.capacity(), 1);
                super::resources::visit_args(args, v);
            }
            Phase::AssertFunction(args)
            | Phase::AssertTest(args, _)
            | Phase::CheckAbortDefault(args)
            | Phase::CheckAbortOption(args)
            | Phase::OwnGuard(_, _, args, _)
            | Phase::Limit(_, args) => super::resources::visit_args(args, v),
            Phase::Status(status) => status.visit_capacity(v),
            Phase::Bindings(b) => b.visit_capacity(v),
            Phase::File(cursor) => cursor.visit_capacity(v),
            Phase::Trial(_, trial) => trial.visit_capacity(v),
            Phase::Monitor(monitor) => monitor.visit_capacity(v),
            Phase::Loader(loader) => loader.visit_capacity(v),
            Phase::Bound(r) => r.visit_capacity(v),
            Phase::Options(options) => options.visit_capacity(v),
            Phase::Report(report) => {
                v.visit_vm_capacity(1, std::mem::size_of_val(report.as_ref()));
                report.visit_capacity(v);
            }
            Phase::Trace(trace) => {
                v.visit_vm_capacity(1, std::mem::size_of_val(trace.as_ref()));
                trace.visit_capacity(v);
            }
            Phase::Exceptions(exceptions) => exceptions.visit_capacity(v),
            Phase::Sow(sow) => sow.visit_capacity(v),
            Phase::SetOptions(targets, _, args) | Phase::UpdateAttributes(_, args, targets) => {
                super::resources::visit_args(args, v);
                visit_vec(v, targets);
            }
            Phase::Message(_, Some(selectors), ..) => {
                visit_selectors(v, selectors, selectors.capacity())
            }
            Phase::Confirmation(confirmation) => confirmation.visit_capacity(v),
            Phase::Package(plan, _) => plan.visit_capacity(v),
            Phase::Iterator(iter) => iter.visit_capacity(v),
            Phase::Once(key) => v.visit_vm_capacity(key.capacity(), 1),
            _ => (),
        }
    }
}

impl Phase {
    pub(super) fn retirement(&self) -> Option<Retirement> {
        self.retirement_guard(false)
    }

    // A new wait replaces the old markers when the receiver is consumed.
    // A detached cleanup runs while the resuming queue still owns its tags.
    pub(super) fn retirement_guard(&self, replacing: bool) -> Option<Retirement> {
        Some(match self {
            #[cfg(test)]
            Self::ObserveInput(wait) => return wait.listener.map(Retirement::Observed),
            Self::CleanupInit(_, cleanup) | Self::CleanupPrimary(cleanup) => {
                Retirement::Cleanup(cleanup.clone())
            }
            Self::Iterator(iter) => iter.retirement(),
            Self::File(cursor) => cursor.retirement(replacing),
            Self::Trial(_, trial) => Retirement::Trial(trial.retirement(replacing)),
            Self::Monitor(monitor) => return monitor.retirement(),
            Self::Loader(loader) => return loader.retirement(),
            Self::Random(state) => Retirement::Random(*state),
            Self::AbortProtect(mark) => Retirement::Abort(*mark),
            Self::Time(prior, _) => Retirement::Time(*prior),
            Self::Memory(prior, _) => Retirement::Memory(*prior),
            Self::Bindings(b) => Retirement::Bindings(b.restore.clone()),
            Self::Bound(r) => Retirement::Bindings(r.clone()),
            Self::CheckAbortFallback(_, true, mark) => Retirement::AbortCheckpoint(*mark),
            Self::Confirmation(c) => return c.retirement_mark().map(Retirement::Messages),
            Self::Reap => Retirement::Reap,
            Self::Report(r) => return r.mark().map(Retirement::Stream),
            Self::Trace(t) => return t.mark().map(|(m, p)| Retirement::Trace(m, p)),
            Self::Data(_, _, mark, prior, _) => Retirement::Data(*mark, *prior),
            Self::PopOptions => Retirement::OptionScope,
            Self::Package(plan, _) => Retirement::Package(plan.clone()),
            Self::Message(_, _, mark, _) => Retirement::Messages(*mark),
            _ => return None,
        })
    }

    pub(super) fn take_iterator_block(&mut self) -> Option<Box<super::bytecode::BodyBlock>> {
        match self {
            Self::Iterator(iter) => iter.block.take(),
            _ => None,
        }
    }

    pub(super) fn resume(
        mut self,
        s: &mut Session,
        result: Outcome,
        machine: &mut Machine,
    ) -> Result<Next, EvalError> {
        // Module can cross the collection watermark both on normal exit
        // and when an initializer fails. Most exits cannot reach it.
        let module = match &self {
            Self::Bound(bindings::Restore::Module(depth)) => Some(*depth),
            Self::Bindings(b) if result.is_err() => match b.restore {
                bindings::Restore::Module(depth) => Some(depth),
                _ => None,
            },
            _ => None,
        };
        if module
            .and_then(|depth| s.module_activations.get(depth))
            .is_some_and(|a| {
                s.gc_candidate_gensyms.len().saturating_add(a.gensyms.len())
                    >= s.gensym_gc_watermark
            })
            || matches!(self, Self::Trial(..))
        {
            return machine.with_caller_roots(s, |s| self.resume_inner(s, result))?;
        }
        let owner = self.take_iterator_block();
        let mut next = self.resume_inner(s, result);
        if let Some(block) = owner {
            match &mut next {
                Ok(Next::IteratorBody(_, iter)) => iter.block = Some(block),
                _ => block.release(&mut machine.program),
            }
        }
        next
    }

    #[inline(always)]
    fn resume_inner(self, s: &mut Session, result: Outcome) -> Result<Next, EvalError> {
        if matches!(result, Err(EvalError::VmError(_)))
            && !matches!(
                self,
                Self::CleanupInit(..) | Self::CleanupPrimary(_) | Self::CleanupFinish(_)
            )
        {
            if let Some(guard) = self.retirement() {
                s.rollback_capture_output(guard.output_boundary());
                guard.restore(&mut AbandonmentContext::vm_fault(s));
            }
            return result.map(Next::Return);
        }
        match self {
            Self::Tail => result.map(Next::Return),
            Self::ScalarGuard(name, body, _snapshot) => {
                if is_system_symbol_name(&result?, "True") {
                    Ok(Next::GuardedScalar(name, body))
                } else {
                    Ok(declined_own_value(s, name))
                }
            }
            Self::OwnGuard(name, body, guards, index) => {
                let symbol = Expr::Atom(Atom::Symbol(name));
                if !is_system_symbol_name(&result?, "True") {
                    return Ok(declined_own_value(s, name));
                }
                Ok(if let Some(guard) = guards.get(index) {
                    Next::Eval(guard.clone(), Self::OwnGuard(name, body, guards, index + 1))
                } else if body == symbol {
                    Next::Return(symbol)
                } else {
                    Next::OwnValue(name, body)
                })
            }
            #[cfg(test)]
            Self::ObservedFunction(_) => s.vm_finish_function_application(result).map(Next::Return),
            Self::FunctionResult => s.vm_finish_function_application(result).map(Next::Return),
            Self::AssertFunction(args) => s.vm_assert_test(args, result?),
            Self::AssertTest(args, function) => s.vm_assert_finish(args, function, result?),
            Self::EmitMessage(key, args) => {
                let text = s.vm_finish_render_message_text(result?, &key, &args[1..], &[]);
                s.push_message_unchecked(&key.symbol.to_string(), &key.tag, text);
                Ok(Next::Return(system_expr("Null")))
            }
            Self::Status(status) => status.resume(s, result?),
            Self::RestoredReference => result.map(|_| Next::Return(system_expr("Null"))),
            Self::Monitor(monitor) => monitor.resume(s, result),
            Self::Trial(original, trial) => {
                trial.restore(s);
                let has_value = match result {
                    Ok(value) => value != original,
                    Err(EvalError::InputRequired { .. }) => true,
                    Err(_) => false,
                };
                Ok(Next::Return(system_expr(if has_value {
                    "True"
                } else {
                    "False"
                })))
            }
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::ObserveInput(_) => result.map(Next::Return),
            Self::File(cursor) => cursor.resume(s, result),
            Self::Loader(loader) => loader.resume(s, result),
            Self::Iterator(iter) => iter.resume(s, result),
            Self::Loop(state) => state.resume(result),
            Self::Report(r) => r.resume(s, result),
            Self::Options(o) => (*o).resume(s, result?),
            Self::PopOptions => {
                s.option_value_scopes.pop();
                s.refresh_memory_owner(
                    crate::runtime::debug_tools::resources::MemoryOwner::OptionValueScopes,
                );
                result.map(Next::Return)
            }
            Self::Data(input, props, mark, prior, started) => s
                .vm_finish_data(
                    input,
                    props.map(|props| *props),
                    mark,
                    prior,
                    started,
                    result,
                )
                .map(Next::Return),
            Self::Trace(t) => t.resume(s, result),
            Self::Catch(..)
            | Self::CatchForm(..)
            | Self::CatchMatch(..)
            | Self::Exceptions(..)
            | Self::Reap
            | Self::ReapGroups(_)
            | Self::Sow(..) => matches::resume(s, self, result),
            Self::CheckAbortOption(args) => s.vm_check_abort_body(&args, result?),
            Self::CheckAbortDefault(args) => s.vm_check_abort_explicit(&args, result?),
            Self::CheckAbortBody(fallback, mode, mark) => {
                let protected = match &result {
                    Ok(_) if s.abort_protect_pending > mark => true,
                    Err(EvalError::Abort) => false,
                    Err(EvalError::ProtectedAbort) => true,
                    _ => return result.map(Next::Return),
                };
                Ok(Next::Eval(
                    fallback,
                    Self::CheckAbortFallback(mode, protected, mark),
                ))
            }
            Self::CheckAbortFallback(mode, protected, mark) => s
                .resume_check_abort_after_fallback(mode, protected, mark, result)
                .map(Next::Return),
            Self::Confirmation(c) => (*c).resume(s, result),
            Self::Package(plan, i) => s.vm_package_form(plan, i, result),
            Self::Bindings(b) => b.advance(s, Some(result)),
            Self::Bound(restore) => restore.finish(s, result).map(Next::Return),
            Self::Timing(..)
            | Self::Limit(..)
            | Self::Time(..)
            | Self::Memory(..)
            | Self::Message(..) => observe::resume(s, self, result),
            _ => control::resume(s, self, result),
        }
    }
}

pub(super) fn start(
    s: &mut Session,
    name: Symbol,
    args: SharedArgs,
    handler: BuiltinFn,
    program: &super::bytecode::Program,
) -> Result<Next, EvalError> {
    match name.name() {
        n if super::loops::FAMILY.contains(&n) => super::loops::start(s, name, args),
        "Catch" | "CatchExceptions" | "Reap" | "Sow" => matches::start(s, name, args, program),
        "Confirm" | "ConfirmAssert" | "ConfirmBy" | "ConfirmQuiet" | "Enclose" => {
            s.vm_confirm_start(name, &args)
        }
        "Assert" => Ok(Next::Eval(
            system_expr("$AssertFunction"),
            Phase::AssertFunction(args),
        )),
        "TestReport" => s.vm_report(args),
        "OptionValue" => s.vm_options(args),
        "Trace" | "TracePrint" | "TraceDetail" => s.vm_trace_start(name, args),
        "EvaluationData" => match args.as_ref() {
            [body] | [body, _] => {
                let prior = s.tracing_enabled;
                let mark = s.output_mark();
                s.tracing_enabled = true;
                Ok(Next::Eval(
                    body.clone(),
                    Phase::Data(
                        body.clone(),
                        args.get(1).cloned().map(Box::new),
                        mark,
                        prior,
                        Instant::now(),
                    ),
                ))
            }
            _ => Ok(Next::Return(s.invalid_call_with_arg_range(
                "EvaluationData",
                &args,
                1,
                2,
            ))),
        },
        "Monitor" => crate::runtime::debug_tools::VmMonitor::start(s, args),
        "ValueQ" => super::retirement::Trial::start(s, &args),
        "RestoreSealedReferences" => s.vm_restore_references(&args),
        "Get" => s.vm_get(&args),
        "Needs" => s.vm_needs(&args),
        "BeginPackage" => s.vm_begin_package(&args),
        "DefinePackage" => s.vm_define_package(&args),
        "CheckAbort" => s.vm_check_abort(&args),
        "Block" => {
            if super::guest::unobserved(program, s) {
                if let Some(value) = bindings::atom_block(s, &args) {
                    return Ok(Next::Return(value));
                }
            }
            bindings::start(s, name, &args)
        }
        "Module" | "With" => bindings::start(s, name, &args),
        "Timing" | "AbsoluteTiming" | "RepeatedTiming" | "MemoryConstrained"
        | "TimeConstrained" | "Check" | "Quiet" => observe::start(s, name, args),
        _ => control::start(s, name, args, handler),
    }
}

fn declined_own_value(s: &Session, name: Symbol) -> Next {
    let symbol = Expr::Atom(Atom::Symbol(name));
    match super::guest::after_stored(s, name) {
        Some(value) if value != symbol => Next::OwnValue(name, value),
        _ => Next::Return(symbol),
    }
}

impl Machine {
    pub(super) fn scope_step(&mut self, s: &mut Session, next: Next) -> Result<(), EvalError> {
        self.program.tracing = s.vm_trace_passes();
        match next {
            Next::Return(value) => {
                self.values.push(value);
                Ok(())
            }
            Next::Eval(mut expr, mut phase) => loop {
                // An evaluated self-evaluating initializer has no observable
                // turn in an unobserved machine. Advance the binding cursor in
                // place so long binding lists stay iterative.
                match phase {
                    Phase::Bindings(bindings)
                        if crate::runtime::expr_is_self_evaluating_atom(&expr)
                            && super::guest::unobserved(&self.program, s) =>
                    {
                        match bindings.advance(s, Some(Ok(expr)))? {
                            Next::Eval(next_expr, next_phase) => {
                                expr = next_expr;
                                phase = next_phase;
                            }
                            other => return self.scope_step(s, other),
                        }
                    }
                    Phase::Bindings(bindings) => {
                        return self.enter_scope(s, expr, Phase::Bindings(bindings), false);
                    }
                    phase => return self.enter_scope(s, expr, phase, false),
                }
            },
            Next::IteratorBody(expr, iter) => {
                self.enter_scope(s, expr, Phase::Iterator(iter), true)
            }
            Next::OwnValue(name, value) => self.push_own_value(s, name, value),
            Next::GuardedScalar(name, value) => self.push_guarded_scalar(s, name, value),
            Next::MatchException(pattern, value, continuation) => {
                self.push_frame(Frame::Reconstruct(Box::new(
                    super::reconstruct::Reconstruction::exception(
                        s,
                        pattern,
                        value,
                        *continuation,
                        self.values.len(),
                    ),
                )));
                Ok(())
            }
            Next::MonitorEventDone => Ok(()),
            Next::Load(request, loader) => self.start_load(s, request, loader),
            Next::ModuleBody {
                body,
                symbols,
                locals,
                restore,
            } => self.enter_module_body(s, body, symbols, locals, restore),
        }
    }

    fn enter_module_body(
        &mut self,
        s: &mut Session,
        body: Expr,
        symbols: Vec<Symbol>,
        locals: crate::runtime::SymbolExprMap,
        restore: bindings::Restore,
    ) -> Result<(), EvalError> {
        let mut values = Vec::with_capacity(symbols.len());
        let mut complete = true;
        for symbol in &symbols {
            let Some(value) = locals.get(symbol) else {
                complete = false;
                break;
            };
            values.push(value.clone());
        }
        let base = self.values.len();
        if complete {
            if let Some(code) = self
                .program
                .module_template_code(s, &body, &symbols, &values, base)?
            {
                self.push_frame(Frame::Scope(Box::new(Scope {
                    base,
                    phase: Phase::Bound(restore),
                    pending: None,
                })));
                self.push_frame(Frame::Code(code));
                return Ok(());
            }
        }
        let substituted = crate::runtime::substitute_lexical_bindings(
            &body,
            &locals,
            &std::collections::BTreeSet::new(),
        );
        self.enter_scope(s, substituted, Phase::Bound(restore), false)
    }

    fn enter_scope(
        &mut self,
        s: &mut Session,
        expr: Expr,
        phase: Phase,
        iterator_body: bool,
    ) -> Result<(), EvalError> {
        let base = self.values.len();
        // The scope hosts the old literal-frame boundary and rechecks stability
        // at delivery. Arm the owner before compiling any other child.
        let host = !self.program.tracing
            && self.program.profile.is_none()
            && s.current_memory_limit.is_none()
            && match &expr {
                Expr::Atom(Atom::Symbol(name)) => {
                    s.symbol_is_atom_evaluation_stable(name)
                        || (matches!(&phase, Phase::Iterator(iter) if iter.hosts_symbol_body(*name))
                            && super::guest::direct_own_value_atom(s, *name, &self.program)
                                .is_some())
                }
                other => super::guest::hostable_literal(other),
            };
        if host {
            self.push_frame(Frame::Scope(Box::new(Scope {
                base,
                phase,
                pending: Some(expr),
            })));
            return Ok(());
        }
        self.push_frame(Frame::Scope(Box::new(Scope {
            base,
            phase,
            pending: None,
        })));
        if iterator_body {
            self.push_scope_code(s, expr)
        } else {
            self.push_expression_compiled(s, expr, false)
        }
    }

    pub(super) fn push_scope_code(&mut self, s: &mut Session, expr: Expr) -> Result<(), EvalError> {
        if let Some(Frame::Scope(scope)) = self.frames.last_mut() {
            if let Phase::Iterator(iter) = &mut scope.phase {
                if iter.awaiting_body() {
                    let code = self.program.iterator_code(
                        s,
                        expr,
                        self.values.len(),
                        #[cfg(test)]
                        Some(iter.observation_head()),
                        &mut iter.block,
                    )?;
                    self.push_frame(Frame::Code(code));
                    return Ok(());
                }
            }
        }
        self.push_expression_compiled(s, expr, false)
    }

    #[cold]
    fn start_load(
        &mut self,
        s: &mut Session,
        mut request: loading::Request,
        mut loader: Box<loading::Loader>,
    ) -> Result<(), EvalError> {
        loop {
            let base = self.values.len();
            self.push_frame(Frame::Scope(Box::new(Scope {
                base,
                phase: Phase::Loader(loader),
                pending: None,
            })));
            match request.start(s)? {
                Next::Load(child, parent) => (request, loader) = (child, parent),
                ready => return self.scope_step(s, ready),
            }
        }
    }

    pub(super) fn raise(
        &mut self,
        s: &mut Session,
        mut err: EvalError,
        profile: &mut super::profile::Active,
    ) -> Result<(), EvalError> {
        use super::machine::settled;
        self.materialize_guarded_scalar();
        while let Some(frame) = self.pop_frame() {
            self.forget_frame(self.frames.len() + 1);
            self.active_evaluations.leave(self.frames.len());
            self.unwind_levels(s, self.frames.len());
            if self.program.profile.is_some() {
                if matches!(err, EvalError::Return { .. })
                    && (matches!(&frame,Frame::Reconstruct(c) if c.return_slot().is_some())
                        || matches!(&frame,Frame::Code(c) if c.catch_return))
                {
                    profile.consume_return(self.frames.len() + 1, &err);
                }
                if matches!(err, EvalError::Return { .. })
                    && matches!(&frame, Frame::Scope(f) if matches!(f.phase, Phase::FunctionResult))
                {
                    profile.close(self.frames.len() + 1, super::profile::End::Next, None);
                }
                profile.returned(self.frames.len() + 1, Some(&err));
            }
            match frame {
                Frame::Code(code) => {
                    if code.catch_return && self.program.tracing {
                        if let EvalError::Return { value } = &err {
                            if let Some((_, _, held)) =
                                self.program.blocks[code.block].completions.last()
                            {
                                if expr_as_symbol(&held.expr).is_some() {
                                    super::trace::pass(s, &held.expr, value);
                                }
                            }
                        }
                    }
                    self.program.release_block(code.block);
                    if code.catch_return {
                        if let EvalError::Return { value } = err {
                            self.values.truncate(code.base);
                            settled::discard(&mut self.state, code.base);
                            settled::accept(&mut self.state, code.base);
                            self.values.push(value);
                            return Ok(());
                        }
                    }
                }
                Frame::NativeReturn(slot) => {
                    self.values.truncate(slot.base);
                    settled::discard(&mut self.state, slot.base);
                    if slot.stops_child() {
                        // The live ABI, not a caller's guest catch, owns this exit.
                        self.push_frame(Frame::NativeReturn(slot));
                        return Err(err);
                    }
                }
                Frame::Prepared(mut target) => {
                    if target.recover_cycle(&err, &mut self.values) {
                        self.push_frame(Frame::Prepared(target));
                        return Ok(());
                    }
                }
                Frame::Reconstruct(cursor) => {
                    if let (Some(base), EvalError::Return { value }) = (cursor.return_slot(), &err)
                    {
                        self.values.truncate(base);
                        settled::discard(&mut self.state, base);
                        settled::accept(&mut self.state, base);
                        self.values.push(value.clone());
                        return Ok(());
                    }
                }
                Frame::Scope(f) => {
                    self.values.truncate(f.base);
                    settled::discard(&mut self.state, f.base);
                    if self.program.profile.is_some() && matches!(f.phase, Phase::Catch(..)) {
                        profile.catch_resume(s, self.frames.len(), Some(&err));
                    }
                    let catches = matches!(
                        (&f.phase, &err),
                        (
                            Phase::Catch(..),
                            EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. }
                        ) | (
                            Phase::FunctionResult | Phase::Dialog,
                            EvalError::Return { .. }
                        ) | (Phase::CleanupInit(..) | Phase::CleanupPrimary(..), _)
                    );
                    match f.phase.resume(s, Err(err), self).and_then(|next| {
                        let depth = self.frames.len() + 1;
                        if catches {
                            settled::forward_control(&mut self.state, depth, f.base, &next);
                        }
                        self.scope_step(s, next)?;
                        if catches && self.frames.len() >= depth {
                            self.settle_operands();
                        }
                        Ok(())
                    }) {
                        Ok(()) => return Ok(()),
                        Err(next) => err = next,
                    }
                }
                _ => (),
            }
        }
        Err(err)
    }
}

pub(in crate::runtime) fn visit_vec<T>(v: &mut dyn FrameRootVisitor, items: &Vec<T>) {
    v.visit_vm_capacity(items.capacity(), size_of::<T>());
}
pub(in crate::runtime) fn visit_selectors(
    v: &mut dyn FrameRootVisitor,
    items: &[MessageSelector],
    capacity: usize,
) {
    v.visit_vm_capacity(capacity, size_of::<MessageSelector>());
    for item in items {
        v.visit_vm_capacity(
            item.symbol.capacity() + item.tag.as_ref().map_or(0, String::capacity),
            1,
        );
    }
}

#[cfg(test)]
impl Scope {
    pub(in crate::runtime) fn iterator_mut(&mut self) -> Option<&mut vm_iteration::Iteration> {
        match &mut self.phase {
            Phase::Iterator(iter) => Some(iter),
            _ => None,
        }
    }

    pub(in crate::runtime) fn armed_cleanup(&self) -> bool {
        matches!(self.phase.retirement(), Some(Retirement::Cleanup(_)))
    }

    #[cfg(test)]
    pub(in crate::runtime) fn pending_literal(base: usize, phase: Phase, expr: Expr) -> Self {
        Self {
            base,
            phase,
            pending: Some(expr),
        }
    }

    #[cfg(test)]
    pub(in crate::runtime) fn has_pending_literal(&self) -> bool {
        self.pending.is_some()
    }

    /// A paused delivery turn: the literal is still pending and the iterator
    /// waits for its body, which is the state an in-place re-arm leaves.
    #[cfg(test)]
    pub(in crate::runtime) fn parked_literal_delivery(&self) -> bool {
        self.pending.is_some()
            && matches!(&self.phase, Phase::Iterator(iter) if iter.awaiting_body())
    }
}

impl Phase {
    pub(super) fn profile_child(&self) -> Option<crate::runtime::profiling::logical::PhaseKey> {
        use crate::runtime::profiling::logical::PhaseKey as Key;
        Some(match self {
            Self::Loop(current) => return current.profile_child(),
            Self::Catch(..) => Key::CatchBodyEvaluate,
            Self::FunctionResult => Key::FunctionApplyEvaluate,
            #[cfg(test)]
            Self::ObservedFunction(..) => Key::FunctionApplyEvaluate,
            Self::Bindings(b) if matches!(b.restore, bindings::Restore::Module(_)) => {
                Key::ModuleInitializer
            }
            Self::Bound(bindings::Restore::Module(_)) => Key::ModuleBody,
            _ => return None,
        })
    }
}
