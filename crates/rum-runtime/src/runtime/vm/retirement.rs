//! A retired input has a real child owner. Only frames above the nearest
//! discard boundary belong to that owner. Caller scopes stay on the machine.
use super::{
    boundary::{Boundary, BoundaryFrame},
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
#[derive(Clone, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Trial(Arc<Mutex<Option<Box<Checkpoint>>>>);

struct Checkpoint {
    snapshot: EvaluationRollbackSnapshot,
    prng: PrngState,
    sink: Option<Box<dyn PrintSink>>,
    policy: CapabilityPolicy,
    suppressed: bool,
}

// The host print sink is opaque, just as it is on Session. All kernel roots
// displaced by the trial are in the same snapshot restored by the walker.
impl FrameRootTrace for Checkpoint {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        self.snapshot.trace_roots(visitor);
        visitor.visit_vm_capacity(1, size_of::<Self>());
    }
}

impl Trial {
    pub(super) fn start(s: &mut Session, args: &[Expr]) -> Result<Next, EvalError> {
        let [target] = args else {
            return Ok(Next::Return(
                s.invalid_call_with_exact_arg_count("ValueQ", args, 1),
            ));
        };
        if s.cached_expr_is_evaluation_stable(target) {
            return Ok(Next::Return(system_expr("False")));
        }
        let checkpoint = Checkpoint {
            snapshot: s.capture_evaluation_rollback_snapshot(),
            prng: s.prng_state,
            sink: s.print_sink.take(),
            policy: s.capability_policy,
            suppressed: s.value_q_effect_suppression_active,
        };
        s.refresh_memory_owner(MemoryOwner::PrintSink);
        s.value_q_effect_suppression_active = true;
        s.capability_policy = s
            .capability_policy
            .denying([Capability::FileWrite, Capability::Process]);
        let trial = Self(Arc::new(Mutex::new(Some(Box::new(checkpoint)))));
        Ok(Next::Eval(
            target.clone(),
            Phase::Trial(target.clone(), trial),
        ))
    }

    pub(in crate::runtime) fn restore(&self, s: &mut Session) {
        let saved = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(saved) = saved {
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
    pub(super) fn restore_panicked_trials(&self, s: &mut Session) {
        for frame in self.frames.iter().rev() {
            if let Frame::Scope(scope) = frame {
                if let Phase::Trial(_, trial) = &scope.phase {
                    trial.restore(s);
                }
            }
        }
    }

    pub(super) fn retire_child(
        &mut self,
        s: &mut Session,
        request: &RuntimeInputRequest,
        profile: &mut super::profile::Active,
    ) -> Result<bool, EvalError> {
        let mut boundary = None;
        for (index, frame) in self.frames.iter().enumerate().rev() {
            let Frame::Scope(scope) = frame else { continue };
            match &scope.phase {
                #[cfg(any(test, feature = "test-continuation-slots"))]
                Phase::ObserveInput(name) => s.vm_observe_input(*name, request)?,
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
        while self.frames.len() > index + 1 {
            match self.frames.pop() {
                Some(Frame::Scope(scope)) => {
                    if let Some(guard) = scope.phase.retirement() {
                        crate::resume_or_suspend!(insert s, BoundaryFrame { payload: Boundary::Scope(guard) });
                    }
                }
                Some(Frame::Code(code)) => self.program.release_block(code.block),
                _ => (),
            }
        }
        let Some(Frame::Scope(scope)) = self.frames.pop() else {
            return Err(super::error("missing child retirement boundary"));
        };
        self.active_evaluations.leave(self.frames.len());
        self.values.truncate(scope.base);
        // ValueQ restores its policy and sink before its rollback drains cleanup.
        if reason != AbandonReason::CheckpointRollbackDiscard {
            s.abandon_pending_suspension(reason);
        }
        let next = scope.phase.resume(
            s,
            Err(EvalError::InputRequired {
                request: request.clone(),
            }),
        )?;
        self.scope_step(s, next)?;
        Ok(true)
    }
}
