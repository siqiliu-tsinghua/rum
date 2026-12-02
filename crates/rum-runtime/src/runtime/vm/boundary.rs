use super::{
    error,
    resources::{ParkedMachine, poll_interrupt},
};
use crate::runtime::kernel_api::{
    AbandonmentContext, FrameAbandon, FrameAbandonAction, FrameAction, FrameRootTrace,
    FrameRootVisitor, SuspensionFrame,
};
use crate::runtime::{EvalError, Session};
use rum_core::Expr;
use std::sync::{Arc, Mutex};

/// Move the parked machine out once and release the lock before any guest work.
#[derive(rum_derive::FrameRootTrace)]
pub(super) struct BoundaryFrame {
    pub(super) machine: Mutex<Option<ParkedMachine>>,
    pub(super) input: bool,
}

impl SuspensionFrame for BoundaryFrame {
    fn resume(
        self: Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> FrameAction {
        let result = outcome.and_then(|value| {
            let ParkedMachine(mut machine) = self
                .machine
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .ok_or_else(|| error("VM continuation was already consumed"))?;
            if session.tracing_enabled != machine.program.tracing {
                return Err(error(
                    "changing tracing during a VM suspension is unsupported",
                ));
            }
            poll_interrupt(session)?;
            if self.input {
                machine.values.push(value);
            }
            machine.drive(session)
        });
        FrameAction::complete(result)
    }
}

impl FrameAbandon for BoundaryFrame {
    fn abandon(self: Arc<Self>, _context: &mut AbandonmentContext<'_>) -> FrameAbandonAction {
        let mut parked = self
            .machine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match parked.as_mut().and_then(|machine| machine.0.cleanup.take()) {
            Some(cleanup) => FrameAbandonAction::evaluate_cleanup(cleanup),
            None => FrameAbandonAction::Discard,
        }
    }
}
