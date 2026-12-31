//! A retired input has a real child owner. Only frames above the nearest
//! discard boundary belong to that owner. Caller scopes stay on the machine.
use super::{
    boundary::Boundary,
    frames::Frame,
    machine::Machine,
    scope::{Next, Phase},
};
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor, PrintSink};
use crate::runtime::session::EvaluationRollbackSnapshot;
use crate::runtime::suspension::AbandonReason;
use crate::runtime::*;
use std::sync::{Arc, Mutex};

pub const FAMILY: &[&str] = &["Monitor", "RestoreSealedReferences", "ValueQ"];

/// The machine and its abandonment marker share a single consumable trial.
pub(in crate::runtime) struct Trial {
    saved: Arc<Mutex<Option<Box<Checkpoint>>>>,
    pub(super) keys_in_guard: bool,
}

struct Checkpoint {
    snapshot: EvaluationRollbackSnapshot,
    prng: PrngState,
    sink: Option<Box<dyn PrintSink>>,
    policy: CapabilityPolicy,
    suppressed: bool,
}

// The host print sink is opaque, just as it is on Session. All kernel roots
// displaced by the trial live in the snapshot until rollback.
impl FrameRootTrace for Trial {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        let saved = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(Checkpoint {
            snapshot,
            sink,
            prng: _,
            policy: _,
            suppressed: _,
        }) = saved.as_deref()
        else {
            return;
        };
        snapshot.trace_roots(visitor);
        snapshot.visit_vm_capacity(visitor, self.keys_in_guard);
        visitor.visit_vm_capacity(1, size_of::<Checkpoint>());
        if let Some(sink) = sink {
            visitor.visit_vm_capacity(1, size_of_val(sink.as_ref()));
        }
    }
}

impl Trial {
    pub(super) fn visit_loader(&self, visit: impl FnOnce(&LoaderSnapshot)) {
        let saved = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(saved) = saved.as_deref() {
            visit(saved.snapshot.loader());
        }
    }

    pub(super) fn retirement(&self, replacing: bool) -> Self {
        Self {
            saved: self.saved.clone(),
            keys_in_guard: self.keys_in_guard && !replacing,
        }
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of_val(self.saved.as_ref()) + 2 * size_of::<usize>());
    }

    pub(super) fn start(s: &mut Session, args: &[Expr]) -> Result<Next, EvalError> {
        let [target] = args else {
            return Ok(Next::Return(
                s.invalid_call_with_exact_arg_count("ValueQ", args, 1),
            ));
        };
        if s.cached_expr_is_evaluation_stable(target) {
            return Ok(Next::Return(system_expr("False")));
        }
        #[cfg(test)]
        record_value_q_rollback_snapshot_capture();
        let checkpoint = Checkpoint {
            snapshot: s.capture_evaluation_rollback_snapshot(),
            prng: s.prng_state,
            sink: s.print_sink.take(),
            policy: s.capability_policy,
            suppressed: s.value_q_effect_suppression_active,
        };
        s.refresh_memory_owner(MemoryOwner::PrintSink);
        #[cfg(test)]
        record_value_q_suppression_setup();
        s.value_q_effect_suppression_active = true;
        s.capability_policy = s
            .capability_policy
            .denying([Capability::FileWrite, Capability::Process]);
        let trial = Self {
            saved: Arc::new(Mutex::new(Some(Box::new(checkpoint)))),
            keys_in_guard: false,
        };
        Ok(Next::Eval(
            target.clone(),
            Phase::Trial(target.clone(), trial),
        ))
    }

    pub(in crate::runtime) fn restore(&self, s: &mut Session) {
        let saved = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(saved) = saved {
            if s.resuming_suspension.is_some() {
                s.refresh_memory_owner(MemoryOwner::ResumingSuspension);
            }
            s.prng_state = saved.prng;
            s.print_sink = saved.sink;
            s.refresh_memory_owner(MemoryOwner::PrintSink);
            s.capability_policy = saved.policy;
            s.value_q_effect_suppression_active = saved.suppressed;
            s.restore_evaluation_rollback_snapshot(saved.snapshot);
        }
    }
}

impl Machine {
    /// Roll back each structural owner in unwind order. No new guest
    /// computation may be started by a Rust panic.
    pub(super) fn restore_panicked_scopes(&self, s: &mut Session, floor: usize) {
        for frame in self.frames.iter().skip(floor).rev() {
            if let Frame::Scope(scope) = frame {
                if let Some(guard) = scope.phase.retirement() {
                    s.rollback_capture_output(guard.output_boundary());
                    guard.restore(&mut crate::runtime::kernel_api::AbandonmentContext::vm_fault(s));
                }
            }
        }
    }

    pub(super) fn retire_child(
        &mut self,
        s: &mut Session,
        _request: &RuntimeInputRequest,
        profile: &mut super::profile::Active,
        floor: usize,
        active: usize,
    ) -> Result<bool, EvalError> {
        self.materialize_guarded_scalar();
        let mut boundary = None;
        for (index, frame) in self.frames.iter().enumerate().skip(floor).rev() {
            if matches!(frame, Frame::NativeReturn(slot) if slot.calling()) {
                // A Rust caller has not yet decided to forward the wait.
                break;
            }
            let Frame::Scope(scope) = frame else { continue };
            match &scope.phase {
                Phase::Trial(..) => {
                    boundary = Some((index, AbandonReason::CheckpointRollbackDiscard));
                    break;
                }
                Phase::Monitor(m) if m.retires_input() => {
                    boundary = Some((index, AbandonReason::HelperBestEffortDiscard));
                    break;
                }
                _ => (),
            }
        }
        let Some((index, reason)) = boundary else {
            return Ok(false);
        };
        if self.program.profile.is_some() {
            profile.retire(index + 1, reason);
        }
        #[cfg(any(test, feature = "test-continuation-slots"))]
        for key in self.input_listeners(s, index + 1) {
            s.vm_observe_input(
                key,
                _request,
                #[cfg(test)]
                Some(reason),
            );
        }
        #[cfg(test)]
        if let Some(key) = self.direct_input_listener(s) {
            Boundary::Scope(super::scope::Retirement::Observed(key), None).park(s);
        }
        self.detach_above(s, index + 1);
        let Some(Frame::Scope(scope)) = self.pop_frame() else {
            return Err(super::error("missing child retirement boundary"));
        };
        self.active_evaluations.leave(self.frames.len());
        self.values.truncate(scope.base);
        self.forget_frame(self.frames.len() + 1);
        super::machine::settled::discard(&mut self.state, scope.base);
        // A cleanup may observe storage after the checkpoint and any file
        // cursors above it have moved out of the running machine.
        if s.current_memory_limit.is_some() {
            self.refresh_active(s, active);
        }
        // ValueQ restores its policy and sink before its rollback drains cleanup.
        if reason != AbandonReason::CheckpointRollbackDiscard {
            self.with_caller_roots(s, |s| s.abandon_pending_suspension(reason))?;
        }
        let next = scope.phase.resume(
            s,
            Err(EvalError::InputRequired {
                request: _request.clone(),
            }),
            self,
        )?;
        self.scope_step(s, next)?;
        Ok(true)
    }

    /// Transfer only the child's retirement actions, in unwind order. The
    /// caller, including any older native return boundary, is still live.
    pub(super) fn detach_above(&mut self, s: &mut Session, floor: usize) {
        // The first borrowed child with a queued receiver has already
        // installed every guard above its return slot.
        let queued = self
            .frames
            .iter()
            .enumerate()
            .skip(floor.saturating_sub(1))
            .find_map(|(i, frame)| {
                matches!(frame, Frame::NativeReturn(n) if n.transfer.is_some()).then_some(i)
            })
            .unwrap_or(self.frames.len());
        let caller = s.evaluation_depth;
        while self.frames.len() > floor {
            match self.pop_frame() {
                Some(Frame::Scope(mut scope)) => {
                    if let Some(block) = scope.phase.take_iterator_block() {
                        block.release(&mut self.program);
                    }
                    let index = self.frames.len();
                    if index < queued {
                        // As in queue_segment, leave a detached file's form
                        // before the drain saves the caller's environment.
                        if let Phase::File(cursor) = &scope.phase {
                            cursor.leave_segment(s);
                        }
                        if let Some(guard) = scope.phase.retirement() {
                            s.evaluation_depth
                                .restore(self.projected_depth(index).unwrap_or(caller.get()));
                            let stack = self.projected_prefix(index);
                            Boundary::Scope(guard, stack).park(s);
                            s.evaluation_depth = caller;
                        }
                    }
                }
                Some(Frame::Code(code)) => self.program.release_block(code.block),
                _ => (),
            }
        }
        self.active_evaluations.leave(floor);
        self.discard_levels(floor);
        self.forget_frame(floor + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::kernel_data::control_data::vm_iteration::Iteration;
    use crate::runtime::native_stack_guard::NativeStackEntry;
    use crate::runtime::vm::scope::Scope;

    #[test]
    fn retired_iterator_releases_its_own_program_interval() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        s.iteration_product_budget.set((7, 99));
        let expr = s.lower_text("InputString[1]").unwrap();
        let mut m = Machine::new(&s, system_expr("Null")).unwrap();
        let mark = m.program.watermark();
        let Next::Eval(_, trial) = Trial::start(&mut s, std::slice::from_ref(&expr)).unwrap()
        else {
            panic!("expected an active ValueQ trial");
        };
        // Mount the iterator immediately above the trial. A temporary for an
        // enclosing call would later truncate the same interval and mask a leak.
        m.replace_frames(vec![Frame::Scope(Box::new(Scope {
            base: 0,
            phase: trial,
            pending: None,
        }))]);
        let bounds = s.lower_text("{i,2}").unwrap();
        let step =
            Iteration::start(&mut s, Symbol::system("Table"), vec![expr, bounds].into()).unwrap();
        m.scope_step(&mut s, step).unwrap();
        assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("True"));
        assert_eq!(
            m.program.watermark(),
            mark,
            "direct retirement releases the iterator interval"
        );
        assert_eq!(s.iteration_product_budget.get(), (7, 99));
    }
}
