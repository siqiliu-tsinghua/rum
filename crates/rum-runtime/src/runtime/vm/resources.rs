//! Byte budgets and interrupt boundaries for the explicit-stack interpreter.
use super::bytecode::Instruction;
use super::frames::Frame;
use super::machine::Machine;
use crate::runtime::debug_tools::resources::{MemoryOwner, vm_payload_bytes};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session};
use rum_core::{Expr, SharedArgs, Symbol};
use std::time::Instant;

#[inline(always)]
pub(super) fn poll_interrupt(session: &Session) -> Result<(), EvalError> {
    #[cfg(test)]
    {
        super::reconstruct::probe::exact::poll(session);
        if let Some(observe) = super::machine::probe::POLL_HOOK.get() {
            observe(session);
        }
    }
    if session.interrupt_armed {
        if session.active_accepted_request_is_cancelled() {
            return Err(EvalError::Cancelled);
        }
        if session
            .eval_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(EvalError::TimeConstraintExceeded);
        }
    }
    Ok(())
}

/// The host may request cancellation *inside* a synchronous print sink.
/// Preserve the evaluator's bounded guest poll interval so a following
/// input stop can publish its cleanup owners before the request retires.
/// A wake, queued answer, native wait, debugger or drain always polls now.
#[inline(always)]
pub(super) fn poll_guest(s: &Session) -> Result<bool, EvalError> {
    #[cfg(test)]
    {
        return poll_guest_slow(s);
    }
    #[cfg(not(test))]
    {
        if !s.interrupt_armed {
            return Ok(false);
        }
        if s.active_accepted_request_may_be_cancelled()
            || s.eval_deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return poll_guest_slow(s);
        }
        Ok(false)
    }
}

#[inline(never)]
fn poll_guest_slow(s: &Session) -> Result<bool, EvalError> {
    match poll_interrupt(s) {
        Err(EvalError::Cancelled)
            if !s.abandonment_active
                && s.engine.within_output_interval()
                && s.eval_deadline.is_none_or(|d| Instant::now() < d) =>
        {
            Ok(true)
        }
        result => result.map(|()| false),
    }
}

/// The host boundary owns the machine inline. Root derivation still checks
/// every payload; the additional visitor channel describes its backing arrays.
pub(super) struct ParkedMachine(pub Machine);

impl FrameRootTrace for ParkedMachine {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        self.0.visit_payload(visitor);
    }
}

/// SharedArgs is an Arc<Vec<Expr>>. The live entries have already been
/// visited as expression occurrences. Include the backing allocation and
/// spare slots once per retained argument list.
#[inline]
#[doc(hidden)]
pub fn visit_args(args: &SharedArgs, v: &mut dyn FrameRootVisitor) {
    v.visit_vm_capacity(1, 2 * size_of::<usize>() + size_of::<Vec<Expr>>());
    v.visit_vm_capacity(args.capacity() - args.len(), size_of::<Expr>());
}

impl Machine {
    fn visit_payload(&self, visitor: &mut dyn FrameRootVisitor) {
        self.trace_roots(visitor);
        fn vector<T>(v: &Vec<T>, visitor: &mut dyn FrameRootVisitor) {
            visitor.visit_vm_capacity(v.capacity(), size_of::<T>());
        }
        if let Some(state) = &self.state {
            visitor.visit_vm_capacity(1, size_of_val(state.as_ref()));
            vector(&state.returns, visitor);
            if let Some(settled) = &state.settled {
                settled.visit_capacity(visitor);
            }
            if let Some(meter) = &state.meter {
                meter.visit_capacity(visitor);
            }
        }
        self.active_evaluations.visit_capacity(visitor);
        visitor.visit_vm_capacity(
            self.closed_own_values.capacity(),
            size_of::<(Symbol, u64, u64)>(),
        );
        vector(&self.values, visitor);
        vector(&self.frames, visitor);
        for frame in &self.frames {
            match frame {
                Frame::Code(code) => vector(&code.locals, visitor),
                Frame::Literal(_) | Frame::GuardedScalar(_) => (),
                Frame::NativeReturn(slot) => slot.visit_capacity(visitor),
                Frame::Each(each) => {
                    visit_args(&each.elements, visitor);
                    vector(&each.captures, visitor);
                }
                Frame::Feedback(f) => f.visit_capacity(visitor),
                Frame::Prepared(f) => f.visit_capacity(visitor),
                Frame::Scope(f) => f.visit_capacity(visitor),
                Frame::Library(c) => c.visit_capacity(visitor),
                Frame::Reconstruct(f) => f.visit_capacity(visitor),
            }
        }
        if let Some(plan) = &self.program.profile {
            plan.visit_capacity(visitor);
        }
        vector(&self.program.temporaries, visitor);
        vector(&self.program.definitions, visitor);
        vector(&self.program.blocks, visitor);
        for block in &self.program.blocks {
            vector(&block.code, visitor);
            block.guards.visit_capacity(visitor);
            vector(&block.completions, visitor);
            vector(&block.sources, visitor);
            vector(&block.operand_depths, visitor);
            vector(&block.parameters, visitor);
            for (_, _, source) in &block.completions {
                vector(&source.parameters, visitor);
            }
            for instruction in block {
                match instruction {
                    Instruction::Guest(op) => op.visit_capacity(visitor),
                    Instruction::TracePass(path) | Instruction::Each(_, _, path) => {
                        vector(path, visitor)
                    }
                    Instruction::Residual(held, _, _)
                    | Instruction::EvaluateHeld(held, _)
                    | Instruction::InvalidConditional(_, held) => vector(&held.parameters, visitor),
                    Instruction::Reject(message) => {
                        visitor.visit_vm_capacity(message.capacity(), 1)
                    }
                    _ => (),
                }
            }
        }
        self.program.visit_template_capacity(visitor);
    }

    pub(super) fn charge_active(
        &mut self,
        session: &mut Session,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        self.refresh_active(session, enclosing);
        session.enforce_vm_storage()
    }

    pub(super) fn refresh_active(&mut self, session: &mut Session, enclosing: usize) {
        self.materialize_guarded_scalar();
        self.meter_levels(session);
        session.set_vm_active_bytes(enclosing.saturating_add(self.payload_bytes()));
    }

    pub(super) fn payload_bytes(&self) -> usize {
        size_of::<Machine>().saturating_add(vm_payload_bytes(|v| self.visit_payload(v)))
    }
}

mod depth;
mod same_test;
pub(super) use depth::{StackEntry, enclosing_guest, native_frames_limit};

struct ScopedStorage<'a> {
    session: &'a mut Session,
    outer: usize,
}

impl Drop for ScopedStorage<'_> {
    fn drop(&mut self) {
        self.session.engine.debug.native_storage_bytes = self.outer;
        self.session.refresh_memory_owner(MemoryOwner::VmExecution);
    }
}

impl Session {
    // Native storage survives a borrowed machine's refresh of active_bytes.
    // Restore the enclosing subtotal even on a panic or a nested suspension.
    fn with_native_storage<T>(&mut self, total: usize, run: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.engine.debug.native_storage_bytes, total);
        let guard = ScopedStorage {
            session: self,
            outer,
        };
        guard.session.refresh_memory_owner(MemoryOwner::VmExecution);
        run(guard.session)
    }

    pub(in crate::runtime) fn with_native_loader_keys<T>(
        &mut self,
        bytes: usize,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if bytes == 0 {
            return run(self);
        }
        self.with_native_storage(
            self.engine.debug.native_storage_bytes.saturating_add(bytes),
            run,
        )
    }

    /// Active and queued owners contribute to the same maintained total.
    /// This check must never discharge a builtin's Preflight obligation.
    pub(in crate::runtime) fn enforce_vm_storage(&self) -> Result<(), EvalError> {
        if let Some(limit) = self.current_memory_limit {
            let total = self
                .checkpoint_memory_proxy_bytes()
                .and_then(|n| n.checked_add(self.retained_admission_bytes()?));
            if total.is_none_or(|n| n > limit) {
                return Err(EvalError::MemoryConstraintExceeded { limit });
            }
        }
        Ok(())
    }

    /// The enclosing Get state stays immutable on the wake driver's stack.
    /// Publish its backing even on an unarmed wake, since a child may observe
    /// or arm. Restore the exact enclosing charge on every exit.
    pub(in crate::runtime) fn with_displaced_guest_bytes<T>(
        &mut self,
        bytes: usize,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

        if bytes == 0 {
            return run(self);
        }
        let enclosing = self.engine.active_bytes();
        self.set_vm_active_bytes(enclosing.saturating_add(bytes));
        let outcome = catch_unwind(AssertUnwindSafe(|| run(self)));
        self.set_vm_active_bytes(enclosing);
        match outcome {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    pub(super) fn set_vm_active_bytes(&mut self, bytes: usize) {
        let debug = &mut self.engine.debug;
        if debug.active_bytes != bytes {
            debug.active_bytes = bytes;
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::VmExecution,
            );
        }
    }
}

#[cfg(test)]
mod tests;
