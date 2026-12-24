mod options;
use super::*;
use crate::runtime::suspension::trace::{FrameRootTrace, FrameRootVisitor};

impl Session {
    pub(in crate::runtime) fn eval_monitor(&mut self, args: &[Expr]) -> Result<Expr, EvalError> {
        if args.len() < 2 {
            return Ok(self.invalid_call_with_arg_range("Monitor", args, 2, usize::MAX));
        }

        if args.len() > 2 {
            return self.eval_option_syntax(
                Expr::call(system_expr("List"), args[2..].to_vec()),
                options::MonitorOptionWorking::syntax(args),
            );
        }
        options::read_evaluation_monitor(self, args, None)
    }

    fn start_monitor(
        &mut self,
        args: &[Expr],
        evaluation_monitor: Option<Expr>,
        step_monitor: Option<Expr>,
    ) -> Result<Expr, EvalError> {
        self.push_accounted_monitor_scope(MonitorScope {
            display_expr: args[1].clone(),
            evaluation_monitor,
            step_monitor,
            last_display: None,
        });
        let last_index = self.monitor_scopes.len().saturating_sub(1);
        if let Err(error) = self.refresh_monitor_scope_display(last_index) {
            self.pop_accounted_monitor_scope();
            return Err(error);
        }

        let body_result = self.evaluate(args[0].clone());
        let outcome = crate::resume_or_suspend!(
            self,
            body_result,
            ok(value) => Ok(value),
            suspend => EvalMonitorSuspensionFrame,
        );

        match outcome {
            Err(EvalError::InputRequired { request }) => Err(EvalError::InputRequired { request }),
            outcome => self.finish_monitor(outcome),
        }
    }

    fn finish_monitor(&mut self, outcome: Result<Expr, EvalError>) -> Result<Expr, EvalError> {
        let last_index = self.monitor_scopes.len().saturating_sub(1);
        let rendered = self.refresh_monitor_scope_display(last_index);
        self.pop_accounted_monitor_scope();
        rendered?;
        outcome
    }

    fn refresh_monitor_scope_display(&mut self, index: usize) -> Result<(), EvalError> {
        if self.abandonment_active {
            return Ok(());
        }
        let Some(display_expr) = self
            .monitor_scopes
            .get(index)
            .map(|scope| scope.display_expr.clone())
        else {
            return Ok(());
        };

        match self.evaluate(display_expr) {
            Ok(value) => {
                self.emit_monitor_display(index, &value)?;
            }
            Err(EvalError::InputRequired { .. }) => {
                self.abandon_pending_suspension(AbandonReason::HelperBestEffortDiscard);
            }
            Err(_) => {}
        }
        Ok(())
    }
}

#[derive(rum_derive::FrameRootTrace)]
struct EvalMonitorSuspensionFrame;

impl crate::runtime::suspension::SuspensionFrame for EvalMonitorSuspensionFrame {
    fn resume(
        self: std::sync::Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> crate::runtime::suspension::FrameAction {
        let resumed = (|| session.finish_monitor(outcome))();
        crate::runtime::suspension::FrameAction::complete(resumed)
    }
}

impl crate::runtime::suspension::FrameAbandon for EvalMonitorSuspensionFrame {
    fn abandon(
        self: std::sync::Arc<Self>,
        context: &mut crate::runtime::suspension::AbandonmentContext<'_>,
    ) -> crate::runtime::suspension::FrameAbandonAction {
        context.pop_monitor_scope();
        crate::runtime::suspension::FrameAbandonAction::Discard
    }
}

impl Session {
    #[inline(always)]
    fn emit_monitor_display(&mut self, index: usize, value: &Expr) -> Result<(), EvalError> {
        let rendered = render_echo_fragment(value);
        let should_emit = self
            .monitor_scopes
            .get(index)
            .and_then(|current| current.last_display.as_ref())
            .map_or(true, |current| current != &rendered);

        if should_emit {
            self.push_print(rendered.clone())?;
        }

        if let Some(current) = self.monitor_scopes.get_mut(index) {
            let before = current.last_display.as_ref().map_or(0, String::capacity);
            let after = rendered.capacity();
            current.last_display = Some(rendered);
            self.release_memory_owner(super::resources::MemoryOwner::MonitorScopes, before);
            self.charge_memory_owner(super::resources::MemoryOwner::MonitorScopes, after);
        }
        Ok(())
    }
}

pub(in crate::runtime) mod vm;
