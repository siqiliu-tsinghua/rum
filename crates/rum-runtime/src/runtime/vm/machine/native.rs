//! A downstream builtin borrows this machine through its `&mut Session` ABI.
//! A synchronous evaluate stops at the live call. Only a forwarded input wait
//! converts it to a one-Expr return; we never capture or replay the Rust call.
use super::{Machine, error};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::suspension::{AbandonReason, SuspensionGeneration};
use crate::runtime::vm::{Engine, Mode, bytecode::Stamp, frames::Frame, profile};
use crate::runtime::{
    BuiltinFn, EvalError, Session, eval_dispatch::builtin_memory_growth_test_enabled,
};
use rum_core::{Expr, SharedArgs, Symbol};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) enum Binding {
    Extension(u64),
    Companion(Stamp),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct NativeReturn {
    pub(in crate::runtime::vm) base: usize,
    name: Symbol,
    binding: Binding,
    args: SharedArgs,
    projected: bool,
    /// Some while Rust can receive a synchronous answer. The parent and
    /// child share the same VM charge; don't charge the borrowed stack twice.
    enclosing: Option<usize>,
    pub(super) child: Option<(SuspensionGeneration, usize)>,
    pub(in crate::runtime::vm) transfer: Option<super::super::boundary::Transfer>,
}

impl NativeReturn {
    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        super::super::resources::visit_args(&self.args, v);
    }

    pub(in crate::runtime::vm) fn calling(&self) -> bool {
        self.enclosing.is_some()
    }
    pub(in crate::runtime::vm) fn stops_child(&self) -> bool {
        self.calling() || self.transfer.is_some()
    }
    pub(super) fn check_operand(&self, len: usize) -> Result<(), EvalError> {
        if len.checked_sub(self.base) != Some(1) {
            return Err(error("invalid native return slot"));
        }
        Ok(())
    }
    pub(super) fn spec(&self, s: &Session) -> Result<crate::runtime::BuiltinSpec, EvalError> {
        match self.binding {
            Binding::Extension(epoch) => s.extension_spec(self.name, epoch),
            Binding::Companion(at) => {
                at.check_binding(s, &self.name)?;
                s.builtin_dispatch_spec_for_symbol(&self.name)
                    .ok_or_else(|| error("missing accounting companion"))
            }
        }
    }

    pub(super) fn finish(&self, s: &mut Session, value: Expr) -> Result<Expr, EvalError> {
        let spec = self.spec(s)?;
        s.enforce_active_resource_limits_for_expr(&value)?;
        let result = Ok(value);
        if builtin_memory_growth_test_enabled()
            && !(self.projected
                && matches!(
                    spec.memory_growth,
                    crate::runtime::MemoryGrowthContract::Preflight
                ))
        {
            s.validate_builtin_memory_growth_slow(
                spec.name,
                spec.memory_growth,
                &self.args,
                s.builtin_memory_projection_count.get(),
                &result,
            );
        }
        result
    }
}

impl Engine {
    pub(super) fn take_native(&mut self) -> Option<Box<Machine>> {
        match &mut self.mode {
            Mode::Vm(debug) => debug.native.take(),
            Mode::Walker => None,
        }
    }
    pub(super) fn lend_native(&mut self, machine: Box<Machine>) -> Result<(), EvalError> {
        match &mut self.mode {
            Mode::Vm(debug) if debug.native.is_none() => {
                debug.native = Some(machine);
                Ok(())
            }
            _ => Err(error("invalid native VM owner")),
        }
    }
}

// An extension can explicitly request a kernel algorithm via the existing
// data APIs. The operation is chosen by that request, never the registered
// name. The same native return slot then owns the entire guest continuation.
enum Child {
    Expression(Expr),
    Exceptions(SharedArgs),
    Rewrite(crate::runtime::RewriteDataBuiltin, SharedArgs),
}

impl Session {
    pub(in crate::runtime) fn vm_delegate_exceptions(
        &mut self,
        args: &SharedArgs,
    ) -> Option<Result<Expr, EvalError>> {
        let machine = self.engine.take_native()?;
        Some(machine.evaluate_native(self, Child::Exceptions(args.clone())))
    }

    pub(in crate::runtime) fn vm_delegate_rewrite(
        &mut self,
        operation: crate::runtime::RewriteDataBuiltin,
        args: &SharedArgs,
    ) -> Option<Result<Expr, EvalError>> {
        let machine = self.engine.take_native()?;
        Some(machine.evaluate_native(self, Child::Rewrite(operation, args.clone())))
    }

    /// A reentrant public request publishes its own suspension and report.
    /// Keep the enclosing loan out of low-level evaluate until publication,
    /// including when the independent request fails or unwinds.
    pub(in crate::runtime) fn evaluate_vm_request(
        &mut self,
        expr: Expr,
    ) -> Result<Expr, EvalError> {
        if !self.engine.displace_native() {
            return self.evaluate(expr);
        }
        let result = catch_unwind(AssertUnwindSafe(|| self.evaluate(expr)));
        self.engine.restore_native()?;
        match result {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        }
    }

    /// Raw top-level input is not a tail handoff. Transfer just the child
    /// guards to the existing ordered abandonment drain before it runs.
    pub(in crate::runtime::vm) fn detach_native_child(&mut self) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            if let Some(mut machine) = debug.native.take() {
                machine.discard_child(self);
                if let Mode::Vm(debug) = &mut self.engine.mode {
                    debug.native = Some(machine);
                }
            }
        }
    }
}

impl Machine {
    fn discard_child(&mut self, s: &mut Session) {
        let Some(index) = self
            .frames
            .iter()
            .rposition(|f| matches!(f, Frame::NativeReturn(r) if r.calling()))
        else {
            return;
        };
        if let Frame::NativeReturn(slot) = &mut self.frames[index] {
            self.values.truncate(slot.base);
            slot.child = None;
        }
        if let Some(p) = self.take_profile() {
            p.abandon(AbandonReason::HelperBestEffortDiscard);
        }
        self.detach_above(s, index + 1);
        if let Frame::NativeReturn(slot) = &mut self.frames[index] {
            slot.transfer = None;
        }
    }

    pub(super) fn evaluate_child(
        self: Box<Self>,
        s: &mut Session,
        expr: Expr,
    ) -> Result<Expr, EvalError> {
        self.evaluate_native(s, Child::Expression(expr))
    }

    fn evaluate_native(
        mut self: Box<Self>,
        s: &mut Session,
        work: Child,
    ) -> Result<Expr, EvalError> {
        let bytes = s.engine.active_bytes();
        // Projections made by guest code belong to the nested call, never
        // to the lending builtin, even when its child suspends or panics.
        let projections = s.builtin_memory_projection_count.get();
        let segment = s.engine.enter_segment(true);
        let result = catch_unwind(AssertUnwindSafe(|| self.child_segment(s, work)));
        s.engine.leave_segment(segment);
        s.builtin_memory_projection_count.set(projections);
        // A child can grow the program or retain a new wait. Refresh the
        // actual borrowed machine before the callback allocates its frame.
        if s.current_memory_limit.is_some() && result.is_ok() {
            self.refresh_active(s, self.native_enclosing().unwrap_or_default());
        } else {
            s.set_vm_active_bytes(bytes);
        }
        s.engine.lend_native(self)?;
        // A native diagnostic owner can finish its physical call before
        // appending its boundary. Capture the caller and cleanup contexts
        // while that invocation is still live, before dropping its guards.
        if matches!(result, Ok(Err(EvalError::InputRequired { .. })))
            && crate::runtime::profiling::logical::resume_profile_configured()
        {
            s.reserve_vm_child();
        }
        match result {
            Ok(outcome) => outcome,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn native_enclosing(&self) -> Option<usize> {
        self.frames.iter().rev().find_map(|f| match f {
            Frame::NativeReturn(n) => n.enclosing,
            _ => None,
        })
    }

    fn child_segment(&mut self, s: &mut Session, work: Child) -> Result<Expr, EvalError> {
        let Some(Frame::NativeReturn(slot)) = self.frames.last() else {
            return Err(error("native child already outstanding"));
        };
        let enclosing = slot
            .enclosing
            .ok_or_else(|| error("inactive native call"))?;
        // Raw queued input may retire a separately published request. It
        // cannot overwrite the return slot of an outstanding borrowed child.
        let takeover = s.pending_request.is_some() && !s.queued_input_responses.is_empty();
        if self.values.len() != slot.base
            || slot.child.is_some()
            || (s.pending_suspension_generation().is_some() && !takeover)
        {
            return Err(error("occupied native return slot"));
        }
        self.recheck_callers(s)?;
        s.poll_resumed_native_stack()?;
        let floor = self.frames.len();
        let mut child = profile::Active::default();
        match work {
            Child::Expression(expr) => self.push_expression_compiled(s, expr, true)?,
            Child::Exceptions(args) => {
                let next =
                    crate::runtime::kernel_data::control_data::VmExceptions::start(s, &args)?;
                self.scope_step(s, next)?;
            }
            Child::Rewrite(operation, args) => {
                use crate::runtime::RewriteDataBuiltin as Op;
                let name = match operation {
                    Op::Cases => "Cases",
                    Op::DeleteCases => "DeleteCases",
                    Op::MatchQ => "MatchQ",
                    Op::Replace => "Replace",
                    Op::ReplaceAll => "ReplaceAll",
                    Op::ReplaceAllUnheld => "ReplaceAllUnheld",
                    Op::ReplaceList => "ReplaceList",
                    Op::ReplaceRepeated => "ReplaceRepeated",
                };
                let cursor = crate::runtime::vm::reconstruct::Reconstruction::new(
                    Symbol::system(name),
                    args,
                    self.values.len(),
                );
                self.frames.push(Frame::Reconstruct(Box::new(cursor)));
            }
        }
        let result = self.run_segment(s, &mut child, enclosing, floor);
        if matches!(result, Err(EvalError::InputRequired { .. })) {
            self.park_profile(&mut child, true);
            let Some(Frame::NativeReturn(slot)) = self.frames.get_mut(floor - 1) else {
                return Err(error("missing native child slot"));
            };
            slot.child = s.vm_input_slot();
        }
        result
    }

    pub(in crate::runtime::vm) fn native_call(
        &mut self,
        s: &mut Session,
        name: Symbol,
        binding: Binding,
        handler: BuiltinFn,
        args: SharedArgs,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        s.poll_resumed_native_stack()?;
        let index = self.frames.len();
        let owner = s.pending_suspension_generation();
        self.frames.push(Frame::NativeReturn(NativeReturn {
            base: self.values.len(),
            name,
            binding,
            args: args.clone(),
            projected: false,
            enclosing: Some(enclosing),
            child: None,
            transfer: None,
        }));
        self.publish_caller();
        let prefix = self.project_levels(s);
        if s.current_memory_limit.is_some() {
            if let Err(err) = self.charge_active(s, enclosing) {
                self.frames.truncate(index);
                self.restore_prefix(s, prefix, false);
                return Err(err);
            }
        }
        let projections = s.builtin_memory_projection_count.get();
        s.engine.lend_native(Box::new(std::mem::take(self)))?;
        let segment = s.engine.enter_segment(true);
        let invoked = catch_unwind(AssertUnwindSafe(|| s.invoke_vm_body(handler, name, &args)));
        s.engine.leave_segment(segment);
        *self = *s
            .engine
            .take_native()
            .ok_or_else(|| error("missing borrowed machine"))?;
        let result = match invoked {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        };
        self.restore_prefix(
            s,
            prefix,
            matches!(result, Err(EvalError::InputRequired { .. })),
        );
        if let Some(Frame::NativeReturn(slot)) = self.frames.get_mut(index) {
            slot.projected = s.builtin_memory_projection_count.get() != projections;
        }
        // A reentrant public resume may have advanced a pre-existing request.
        // It owns the new prompt; never append this raw caller to that owner.
        if s.pending_request.is_some() && matches!(result, Err(EvalError::InputRequired { .. })) {
            return Err(EvalError::NestedEvaluationInputBoundary);
        }
        let waiting = s.vm_input_slot().filter(|(at, _)| Some(*at) != owner);
        if waiting.is_none()
            && !matches!(result, Ok(_) | Err(EvalError::InputRequired { .. }))
            && matches!(self.frames.get(index), Some(Frame::NativeReturn(slot)) if slot.child.is_some())
        {
            // The callback refused its frame and retired the suspension.
            // Preserve that failure, without evaluating the suspended suffix.
            self.frames.truncate(index);
            return result.map(|_| ());
        }
        let checked = self.recheck_callers(s).and_then(|()| {
            let Some(Frame::NativeReturn(slot)) = self.frames.get(index) else {
                return Err(error("missing native return slot"));
            };
            slot.spec(s)?;
            match &result {
                Err(EvalError::InputRequired { request })
                    if waiting.is_some()
                        && s.pending_input_request() == Some(request)
                        && (slot.child == waiting
                            || (slot.transfer.is_some()
                                && slot
                                    .child
                                    .zip(waiting)
                                    .is_some_and(|((old, n), (new, m))| old == new && n < m))
                            || (slot.child.is_none() && self.frames.len() == index + 1)) =>
                {
                    Ok(())
                }
                Err(EvalError::InputRequired { .. } | EvalError::VmPaused) => {
                    Err(error("invalid native input slot"))
                }
                _ if waiting.is_some()
                    || slot.child.is_some()
                    || self.frames.len() != index + 1
                    || self.values.len() != slot.base =>
                {
                    Err(error("invalid native return slot"))
                }
                _ => Ok(()),
            }
        });
        if let Err(fault) = checked {
            if waiting.is_some() {
                #[cfg(any(debug_assertions, test))]
                if s.pending_request.is_none()
                    && !matches!(result, Err(EvalError::InputRequired { .. }))
                {
                    s.assert_terminal_request_owners();
                }
                self.discard_child(s);
                self.with_caller_roots(s, |s| {
                    s.abandon_pending_suspension(AbandonReason::HelperBestEffortDiscard);
                })?;
            }
            self.frames.truncate(index);
            return Err(fault);
        }
        if let Frame::NativeReturn(slot) = &mut self.frames[index] {
            slot.enclosing = None;
        }
        // The same frame consumes a synchronous result or one guest answer
        // after wake. An error unwinds past it without running any Rust tail.
        self.values.push(result?);
        Ok(())
    }
}
