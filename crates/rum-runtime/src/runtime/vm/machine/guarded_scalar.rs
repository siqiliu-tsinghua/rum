//! A selected guarded integer has one Push and one symbol completion. Its
//! active frame owns their roots until its real temporary interval retires.
use super::{Machine, pop};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::native_stack_guard::native_stack_headroom;
use crate::runtime::vm::bytecode::{Block, Instruction, Program};
use crate::runtime::vm::control::Held;
use crate::runtime::vm::frames::{Code, Frame};
use crate::runtime::vm::{error, guest, profile};
use crate::runtime::{EvalError, Session};
use rum_core::{Atom, Expr, Symbol};

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
enum Phase {
    Unissued,
    Issued,
    Completed,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct GuardedScalar {
    value: Expr,
    source: Expr,
    base: usize,
    block: usize,
    catch_return: bool,
    phase: Phase,
}

impl Program {
    pub(in crate::runtime::vm) fn scalar_observed(&self, s: &Session) -> bool {
        self.tracing
            || s.vm_trace_passes()
            || s.resource_limits.evaluation_pass_limit <= 1
            || self.profile.is_some()
            || s.current_memory_limit.is_some()
            || s.current_time_deadline.is_some()
            || s.eval_deadline.is_some()
            || s.engine.debugger_needs_turn()
    }
}

impl GuardedScalar {
    /// Populate the reserved slot using the same first pushes (and hence
    /// backing capacities) as the emitter. No compilation or new ordinal.
    #[cold]
    pub(super) fn materialize(&self, program: &mut Program) -> Code {
        let block = &mut program.blocks[self.block];
        block.push(Instruction::Push(self.value.clone()));
        block.completions.push((0, 1, Held::new(&self.source, &[])));
        let mut code = Code::new(self.block, self.base, Vec::new(), None);
        code.catch_return = self.catch_return;
        code.pc = usize::from(!matches!(self.phase, Phase::Unissued));
        code.next_completion = usize::from(matches!(self.phase, Phase::Completed));
        code
    }
}

impl Frame {
    fn expand_scalar(&mut self, program: &mut Program) {
        if let Self::GuardedScalar(rhs) = self {
            *self = Self::Code(rhs.materialize(program));
        }
    }

    #[cold]
    pub(super) fn scalar_code(&mut self, program: &mut Program) -> Result<&mut Code, EvalError> {
        self.expand_scalar(program);
        match self {
            Self::Code(code) => Ok(code),
            _ => Err(error("missing guarded scalar frame")),
        }
    }
}

impl Machine {
    // Calibrate at the same physical frame on misses and hits. A different
    // resume stack or a smaller live limit must pay the real emitter check.
    #[inline(never)]
    pub(in crate::runtime::vm) fn push_guarded_scalar(
        &mut self,
        s: &mut Session,
        name: Symbol,
        value: Expr,
    ) -> Result<(), EvalError> {
        if self.program.scalar_observed(s) || !Program::catches_own_return(s, name) {
            return self.push_own_value(s, name, value);
        }
        self.active_evaluations.enter(
            self.frames.len() + 1,
            s.evaluation_epoch,
            Expr::Atom(Atom::Symbol(name)),
        )?;
        let base = self.values.len();
        let bytes = native_stack_headroom(s.resource_limits.native_stack_limit);
        let needed = self.program.scalar_headroom;
        if needed != 0 && bytes.is_some_and(|n| n >= needed as usize) {
            let (block, definitions) = self.program.watermark();
            self.program.blocks.push(Block::default());
            self.program.temporaries.push((block, block, definitions));
            self.push_frame(Frame::GuardedScalar(GuardedScalar {
                value,
                source: Expr::Atom(Atom::Symbol(name)),
                base,
                block,
                // No guest step or change to the definitions since admission.
                catch_return: true,
                phase: Phase::Unissued,
            }));
        } else {
            let code = self.program.own_value_code(s, name, value, base)?;
            // An unrepresentably large sample is safe to leave uncalibrated.
            if let Some(n) = bytes.and_then(|n| u32::try_from(n).ok()) {
                self.program.scalar_headroom = n;
            }
            self.push_frame(Frame::Code(code));
        }
        Ok(())
    }

    /// An unexpanded scalar has no child. Expand before transferring control
    /// to an observer, an ordinary child, or the shared unwind machinery.
    pub(in crate::runtime::vm) fn materialize_guarded_scalar(&mut self) {
        let changed = match self.frames.last_mut() {
            Some(frame) if matches!(frame, Frame::GuardedScalar(_)) => {
                frame.expand_scalar(&mut self.program);
                true
            }
            _ => false,
        };
        if changed {
            let after = self
                .frames
                .last()
                .map(|frame| self.frame_weight(frame))
                .unwrap_or(0);
            if let Some(weight) = self.frame_weights.last_mut() {
                let before = *weight;
                *weight = after;
                self.frame_bound = self
                    .frame_bound
                    .saturating_sub(before)
                    .saturating_add(after);
            }
        }
    }

    pub(super) fn guarded_scalar_turn(
        &mut self,
        s: &mut Session,
        profile: &mut profile::Active,
    ) -> Result<(), EvalError> {
        let Some(Frame::GuardedScalar(rhs)) = self.frames.last_mut() else {
            return Err(error("missing guarded scalar frame"));
        };
        match rhs.phase {
            Phase::Unissued => {
                #[cfg(test)]
                {
                    super::probe::record(super::probe::Event::Fetch(0));
                    super::probe::record(super::probe::Event::Issue(0));
                }
                rhs.phase = Phase::Issued;
                self.values.push(rhs.value.clone());
                #[cfg(test)]
                super::probe::after_simple(s, 0, 0, &Instruction::Push(rhs.value.clone()));
            }
            Phase::Issued => {
                rhs.phase = Phase::Completed;
                let result = self
                    .values
                    .last()
                    .ok_or_else(|| error("missing completed expression"))?;
                if !guest::stable_data(s, result) && !s.cached_expr_is_evaluation_stable(result) {
                    let source = rhs.source.clone();
                    let value = pop(&mut self.values, rhs.base)?;
                    self.materialize_guarded_scalar();
                    self.finish_call::<false>(s, &source, value)?;
                }
            }
            Phase::Completed => {
                let (base, block) = (rhs.base, rhs.block);
                self.return_block(base, block, profile)?;
            }
        }
        Ok(())
    }

    #[inline(always)]
    pub(super) fn return_block(
        &mut self,
        base: usize,
        block: usize,
        profile: &mut profile::Active,
    ) -> Result<(), EvalError> {
        if self.values.len().checked_sub(base) != Some(1) {
            return Err(error("code block must return exactly one value"));
        }
        if self.program.profile.is_some() {
            profile.returned(self.frames.len(), None);
        }
        self.program.release_block(block);
        self.pop_frame();
        self.active_evaluations.leave(self.frames.len());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
