use super::{
    error,
    resources::{ParkedMachine, poll_interrupt},
    scope::Retirement,
};
use crate::runtime::kernel_api::{
    AbandonmentContext, FrameAbandonAction, FrameRootTrace, FrameRootVisitor, SuspensionFrame,
};
use crate::runtime::suspension::{OutputBoundary, VmRole};
use crate::runtime::{EvalError, Session};
use rum_core::Expr;
use std::sync::{Arc, Mutex};

pub(super) type Transfer = Arc<Mutex<Option<ParkedMachine>>>;

/// A queued receiver owns its allocation. A NativeReturn only writes to an
/// empty receiver and relinquishes the link before moving the machine there.
pub(super) struct Receiver(pub Transfer);

impl FrameRootTrace for Receiver {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        visitor.visit_vm_capacity(1, size_of_val(self.0.as_ref()) + 2 * size_of::<usize>());
        self.0.trace_roots(visitor);
    }
}

/// VM expression receivers share a compact queue with native continuations.
/// Only the VM can construct a parked machine or arm a restoration. A native
/// trait implementation cannot impersonate either by reporting a role.
#[derive(Clone)]
pub(in crate::runtime) enum ValueSlot {
    Vm(Arc<Parked>),
    Native(Arc<dyn SuspensionFrame>),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Parked(Boundary);

#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Boundary {
    Machine {
        machine: Receiver,
        floor: usize,
        base: usize,
        input: Option<crate::runtime::RuntimeInputKind>,
        caller_depth: usize,
    },
    Scope(Retirement, Option<usize>),
}

impl Boundary {
    pub(super) fn park(self, session: &mut Session) {
        session.insert_vm_boundary(Parked(self));
    }
}

impl Parked {
    pub(in crate::runtime) fn role(&self) -> VmRole {
        match self.0 {
            Boundary::Machine { input, .. } => VmRole::Machine(input),
            Boundary::Scope(_, stack) => VmRole::Scope(stack),
        }
    }

    pub(in crate::runtime) fn output_boundary(&self) -> OutputBoundary {
        match &self.0 {
            Boundary::Scope(guard, _) => guard.output_boundary(),
            Boundary::Machine { .. } => OutputBoundary::default(),
        }
    }

    pub(in crate::runtime) fn wake(
        &self,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> Result<Expr, EvalError> {
        let Boundary::Machine {
            machine,
            floor,
            base,
            input,
            caller_depth,
        } = &self.0
        else {
            return Err(error("unexpected VM scope wakeup"));
        };
        let parked = machine
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(ParkedMachine(mut machine)) = parked else {
            return Err(error("VM continuation was already consumed"));
        };
        if session.resuming_suspension.is_none() {
            // The lone-machine fast path already dropped its markers.
            use super::{frames::Frame, scope::Phase};
            for frame in &mut machine.frames {
                if let Frame::Scope(scope) = frame {
                    match &mut scope.phase {
                        Phase::File(cursor) => cursor.keys_in_guard = false,
                        Phase::Trial(_, trial) => trial.keys_in_guard = false,
                        _ => (),
                    }
                }
            }
        }
        session.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::ResumingSuspension,
        );
        session.evaluation_depth.restore(*caller_depth);
        let wake = outcome.and_then(|value| {
            if session.vm_trace_passes() != machine.program.tracing {
                return Err(error(
                    "changing tracing during a VM suspension is unsupported",
                ));
            }
            poll_interrupt(session)?;
            if machine.values.len() != *base {
                return Err(error("invalid VM wake operand base"));
            }
            Ok(value)
        });
        match wake {
            Ok(value) => {
                if input.is_some() {
                    machine.values.push(value);
                }
                #[cfg(feature = "test-continuation-slots")]
                let _reader = super::oracle::local_reader::enter(input.is_some(), &machine);
                machine.drive_after_wake(session, None, *floor)
            }
            Err(error) => machine.drive_after_wake(session, Some(error), *floor),
        }
    }

    pub(in crate::runtime) fn abandon(
        &self,
        context: &mut AbandonmentContext<'_>,
    ) -> FrameAbandonAction {
        match &self.0 {
            Boundary::Scope(Retirement::Cleanup(cleanup), _) => {
                FrameAbandonAction::evaluate_cleanup(cleanup.clone())
            }
            Boundary::Scope(guard, _) => {
                guard.restore(context);
                FrameAbandonAction::Discard
            }
            Boundary::Machine { machine, .. } => {
                let parked = machine
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(profile) = parked
                    .as_ref()
                    .and_then(|parked| parked.0.state.as_ref()?.profile.as_ref())
                {
                    profile.abandon(context.reason());
                }
                FrameAbandonAction::Discard
            }
        }
    }
}

#[cfg(test)]
impl Parked {
    pub(in crate::runtime) fn cleanup_counts(&self) -> (usize, usize) {
        use super::{frames::Frame, scope::Phase};
        match &self.0 {
            Boundary::Machine { machine, .. } => {
                let owner = machine.0.lock().unwrap();
                let parked = owner.as_ref().unwrap();
                let primary = parked.0.frames.iter().filter(|f| {
                    matches!(f, Frame::Scope(scope) if matches!(scope.phase, Phase::CleanupPrimary(_)))
                }).count();
                (primary, 0)
            }
            Boundary::Scope(Retirement::Cleanup(_), _) => (0, 1),
            _ => (0, 0),
        }
    }
}

impl Parked {
    /// Charge only the direct native return operand. A later VM outside
    /// this segment or a scope guard is never a projection owner.
    pub(in crate::runtime) fn credit_projection(&self) {
        let Boundary::Machine { machine, base, .. } = &self.0 else {
            return;
        };
        let mut parked = machine
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ParkedMachine(machine)) = parked.as_mut() {
            if let Some(super::frames::Frame::NativeReturn(slot)) = machine.frames.last_mut() {
                if slot.base == *base && !slot.stops_child() {
                    slot.projected = true;
                }
            }
        }
    }
}
