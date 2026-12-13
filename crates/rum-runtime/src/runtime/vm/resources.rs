//! Byte budgets and interrupt boundaries for the explicit-stack interpreter.
use super::bytecode::Instruction;
use super::frames::Frame;
use super::machine::Machine;
use crate::runtime::debug_tools::resources::vm_payload_bytes;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, NATIVE_STACK_DEPTH_POLL_STRIDE, Session};
use rum_core::Symbol;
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

/// The host boundary owns the machine inline. Root derivation still checks
/// every payload; the additional visitor channel describes its backing arrays.
pub(super) struct ParkedMachine(pub Machine);

impl FrameRootTrace for ParkedMachine {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        self.0.visit_payload(visitor);
    }
}

impl Machine {
    fn visit_payload(&self, visitor: &mut dyn FrameRootVisitor) {
        self.trace_roots(visitor);
        fn vector<T>(v: &Vec<T>, visitor: &mut dyn FrameRootVisitor) {
            visitor.visit_vm_capacity(v.capacity(), size_of::<T>());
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
                Frame::Literal(_) | Frame::GuardedScalar(_) | Frame::NativeReturn(_) => (),
                Frame::Each(each) => vector(&each.captures, visitor),
                Frame::Feedback(f) => f.visit_capacity(visitor),
                Frame::Prepared(f) => f.visit_capacity(visitor),
                Frame::Scope(f) => f.visit_capacity(visitor),
                Frame::Library(c) => c.visit_capacity(visitor),
                Frame::Reconstruct(f) => f.visit_capacity(visitor),
            }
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
    }

    pub(super) fn charge_active(
        &mut self,
        session: &mut Session,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        self.materialize_guarded_scalar();
        let bytes =
            size_of::<Machine>().saturating_add(vm_payload_bytes(|v| self.visit_payload(v)));
        session.set_vm_active_bytes(enclosing.saturating_add(bytes));
        session.enforce_active_memory_limit_for_projected_bytes(0)
    }

    pub(super) fn check_stack(&self, session: &Session) -> Result<(), EvalError> {
        self.check_stack_at(session, self.frames.len())
    }

    pub(super) fn check_stack_at(&self, session: &Session, frames: usize) -> Result<(), EvalError> {
        // Calibrated with the staged unary call / CompoundExpression program.
        // Each descent adds a call and a body level. The walker samples actual
        // stack bytes every four levels. Debug / optimized frames differ.
        const BYTES_PER_LEVEL: usize = if cfg!(debug_assertions) {
            37 * 512
        } else {
            14 * 512
        };
        let depth = frames.saturating_sub(2).saturating_mul(2);
        let sampled = depth - depth % NATIVE_STACK_DEPTH_POLL_STRIDE;
        let limit = session.resource_limits.native_stack_limit;
        if sampled > 0
            && sampled
                .saturating_mul(BYTES_PER_LEVEL)
                .saturating_add(9 * 1024)
                > limit
        {
            return Err(EvalError::StackLimitExceeded { limit });
        }
        let limit = session.resource_limits.recursion_limit;
        let inline = self.program.max_inline_depth;
        if depth >= limit
            || (inline != 0
                && depth.saturating_add(frames.saturating_mul(inline)) >= limit
                && depth.saturating_add(self.inline_depth()) >= limit)
        {
            return Err(EvalError::RecursionLimitExceeded {
                limit: session.resource_limits.recursion_limit,
            });
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn set_vm_active_bytes(&mut self, bytes: usize) {
        if let super::Mode::Vm(debug) = &mut self.engine.mode {
            if debug.active_bytes != bytes {
                debug.active_bytes = bytes;
                self.refresh_memory_owner(
                    crate::runtime::debug_tools::resources::MemoryOwner::VmExecution,
                );
            }
        }
    }
}
