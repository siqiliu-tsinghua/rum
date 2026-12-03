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
        let parked = self
            .machine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(ParkedMachine(mut machine)) = parked else {
            return FrameAction::complete(Err(error("VM continuation was already consumed")));
        };
        let wake = outcome.and_then(|value| {
            if session.tracing_enabled != machine.program.tracing {
                return Err(error(
                    "changing tracing during a VM suspension is unsupported",
                ));
            }
            poll_interrupt(session)?;
            Ok(value)
        });
        let result = match wake {
            Ok(value) => {
                if self.input {
                    machine.values.push(value);
                }
                machine.drive(session)
            }
            Err(error) => machine.unwind(session).and(Err(error)),
        };
        FrameAction::complete(result)
    }
}

impl FrameAbandon for BoundaryFrame {
    fn abandon(self: Arc<Self>, context: &mut AbandonmentContext<'_>) -> FrameAbandonAction {
        let mut parked = self
            .machine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(machine) = parked.as_mut() {
            while let Some((symbol, saved, depth)) = machine.0.scopes.pop() {
                context.restore_single_block_scope(symbol, saved, depth);
            }
        }
        match parked.as_mut().and_then(|machine| machine.0.cleanup.take()) {
            Some(cleanup) => FrameAbandonAction::evaluate_cleanup(cleanup),
            None => FrameAbandonAction::Discard,
        }
    }
}
