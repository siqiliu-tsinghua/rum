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
        machine: Mutex<Option<ParkedMachine>>,
        input: bool,
    },
    Scope(Retirement),
}

impl SuspensionFrame for BoundaryFrame {
    fn vm_retirement_marker(&self) -> bool {
        matches!(self.payload, Boundary::Scope(_))
    }

    fn output_boundary(&self) -> OutputBoundary {
        match &self.payload {
            Boundary::Scope(guard) => guard.output_boundary(),
            Boundary::Machine { .. } => OutputBoundary::default(),
        }
    }

    fn resume(
        self: Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> FrameAction {
        let Boundary::Machine { machine, input } = &self.payload else {
            return FrameAction::complete(Err(error("unexpected VM scope wakeup")));
        };
        let parked = machine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(ParkedMachine(mut machine)) = parked else {
            return FrameAction::complete(Err(error("VM continuation was already consumed")));
        };
        let wake = outcome.and_then(|value| {
            if session.vm_trace_passes() != machine.program.tracing {
                return Err(error(
                    "changing tracing during a VM suspension is unsupported",
                ));
            }
            poll_interrupt(session)?;
            Ok(value)
        });
        let result = match wake {
            Ok(value) => {
                if *input {
                    machine.values.push(value);
                }
                machine.drive(session)
            }
            Err(error) => machine
                .raise(session, error)
                .and_then(|()| machine.drive(session)),
        };
        FrameAction::complete(result)
    }
}

impl FrameAbandon for BoundaryFrame {
    fn abandon(self: Arc<Self>, context: &mut AbandonmentContext<'_>) -> FrameAbandonAction {
        match &self.payload {
            Boundary::Scope(Retirement::Cleanup(cleanup)) => {
                FrameAbandonAction::evaluate_cleanup(cleanup.clone())
            }
            Boundary::Scope(guard) => {
                guard.restore(context);
                FrameAbandonAction::Discard
            }
            Boundary::Machine { .. } => FrameAbandonAction::Discard,
        }
    }
}
