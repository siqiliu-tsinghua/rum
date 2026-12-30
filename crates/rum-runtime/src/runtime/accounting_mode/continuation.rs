use super::*;
use crate::runtime::suspension::trace::{FrameRootTrace, FrameRootVisitor};
use std::sync::Arc;

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct AccountedCompoundFrame {
    args: SharedArgs,
    index: usize,
    shadow: AccountingShadow,
}

impl SuspensionFrame for AccountedCompoundFrame {
    fn resume(
        self: Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> FrameAction {
        self.shadow.0.resumes.fetch_add(1, Ordering::Relaxed);
        if outcome.is_err() || self.index + 1 >= self.args.len() {
            return FrameAction::complete(outcome);
        }
        drop(outcome);
        let result = AccountingContext {
            session,
            shadow: self.shadow.clone(),
        }
        .compound_from(&self.args, self.index + 1);
        FrameAction::complete(result)
    }
}

impl AccountingContext<'_> {
    pub(super) fn compound_from(
        &mut self,
        args: &SharedArgs,
        start: usize,
    ) -> Result<Expr, EvalError> {
        // Only the final value escapes. End each earlier lifetime before reentry.
        for index in start..args.len() {
            match self.evaluate(args[index].clone()) {
                Ok(value) if index + 1 < args.len() => drop(value),
                Err(EvalError::InputRequired { request }) => {
                    self.shadow.0.suspends.fetch_add(1, Ordering::Relaxed);
                    crate::resume_or_suspend!(insert self.session, AccountedCompoundFrame {
                        args: args.clone(),
                        index,
                        shadow: self.shadow.clone(),
                    });
                    return Err(EvalError::InputRequired { request });
                }
                result => return result,
            }
        }
        Ok(system_expr("Null"))
    }
}
