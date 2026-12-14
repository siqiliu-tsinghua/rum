use super::{
    error,
    resources::{ParkedMachine, poll_interrupt},
    scope::Retirement,
};
use crate::runtime::kernel_api::{
    AbandonmentContext, FrameAbandon, FrameAbandonAction, FrameAction, FrameRootTrace,
    FrameRootVisitor, SuspensionFrame,
};
use crate::runtime::suspension::OutputBoundary;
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

/// One machine handles normal wakeups. The following markers give the existing
/// retirement drain each active scope in unwind order, including a distinct
/// interrupt poll and skipped-cleanup count for every armed cleanup.
#[derive(rum_derive::FrameRootTrace)]
pub(super) struct BoundaryFrame {
    pub(super) payload: Boundary,
}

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

impl SuspensionFrame for BoundaryFrame {
    fn vm_role(&self) -> crate::runtime::suspension::VmRole {
        use crate::runtime::suspension::VmRole;
        match self.payload {
            Boundary::Machine { input, .. } => VmRole::Machine(input),
            Boundary::Scope(_, stack) => VmRole::Scope(stack),
        }
    }

    fn output_boundary(&self) -> OutputBoundary {
        match &self.payload {
            Boundary::Scope(guard, _) => guard.output_boundary(),
            Boundary::Machine { .. } => OutputBoundary::default(),
        }
    }

    fn resume(
        self: Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> FrameAction {
        let Boundary::Machine {
            machine,
            floor,
            base,
            input,
            caller_depth,
        } = &self.payload
        else {
            return FrameAction::complete(Err(error("unexpected VM scope wakeup")));
        };
        let parked = machine
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(ParkedMachine(mut machine)) = parked else {
            return FrameAction::complete(Err(error("VM continuation was already consumed")));
        };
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
        let result = match wake {
            Ok(value) => {
                if input.is_some() {
                    machine.values.push(value);
                }
                machine.drive_after_wake(session, None, *floor)
            }
            Err(error) => machine.drive_after_wake(session, Some(error), *floor),
        };
        FrameAction::complete(result)
    }
}

impl FrameAbandon for BoundaryFrame {
    fn abandon(self: Arc<Self>, context: &mut AbandonmentContext<'_>) -> FrameAbandonAction {
        match &self.payload {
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
