use super::*;

mod release;
use crate::runtime::suspension::trace::{FrameRootTrace, FrameRootVisitor};
pub(super) use release::release_wrapper;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ThreadCallConfig {
    expr: Expr,
    thread_head: Expr,
    arg_spec: ThreadArgSpec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThreadCallNormalizationError {
    InvalidArgCount { actual: usize },
    InvalidArgSpec,
}

impl Session {
    pub(super) fn release_arity_error(&mut self, args: &SharedArgs) -> Expr {
        // The invalid call retains the prepared slots, including any raw
        // Unevaluated payload. Do not clone a wide vector to report arity.
        self.push_message(
            "ReleaseHold",
            "argx",
            format!("expected exactly 1 argument(s), got {}", args.len()),
        );
        Expr::call_with_shared_args(system_expr("ReleaseHold"), args.clone())
    }

    pub(super) fn eval_release_hold(&mut self, args: &SharedArgs) -> Result<Expr, EvalError> {
        let [body] = args.as_slice() else {
            return Ok(self.release_arity_error(args));
        };
        let Some(released) = self.release_hold_once(body)? else {
            return Ok(body.clone());
        };
        let released_result = self.evaluate(released);
        crate::resume_typed_or_suspend!(
            self,
            released_result,
            ok(value) => Ok(value),
            suspend => EvalReleaseHoldSuspensionFrame,
        )
    }

    pub(super) fn eval_thread(
        &mut self,
        head: &Expr,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        let ThreadCallConfig {
            expr,
            thread_head,
            arg_spec,
        } = match self.compile_thread_call_from_resolved_args(args) {
            Ok(config) => config,
            Err(ThreadCallNormalizationError::InvalidArgCount { actual }) => {
                return Ok(self.invalid_call_with_message(
                    "Thread",
                    args,
                    "argx",
                    format!("expected 1, 2, or 3 argument(s), got {actual}"),
                ));
            }
            Err(ThreadCallNormalizationError::InvalidArgSpec) => {
                return Ok(self.invalid_call_with_arg_form(
                    "Thread",
                    args,
                    "expected the third argument to be a standard sequence specification such as All, None, n, -n, {n}, {m, n}, or {m, n, s}",
                ));
            }
        };

        let Expr::Call {
            head: threaded_head,
            args: threaded_args,
        } = &expr
        else {
            return Ok(expr);
        };

        match self.thread_call_args(
            threaded_head.as_ref(),
            threaded_args,
            &thread_head,
            &thread_head,
            &arg_spec,
        )? {
            ThreadingDispatch::NotApplicable => Ok(expr),
            ThreadingDispatch::Threaded(threaded) => Ok(threaded),
            ThreadingDispatch::Mismatch => Ok(Expr::call(head.clone(), args.to_vec())),
        }
    }

    fn compile_thread_call_from_resolved_args(
        &self,
        args: &[Expr],
    ) -> Result<ThreadCallConfig, ThreadCallNormalizationError> {
        match args {
            [expr] => Ok(ThreadCallConfig {
                expr: expr.clone(),
                thread_head: system_expr("List"),
                arg_spec: ThreadArgSpec::All,
            }),
            [expr, thread_head] => Ok(ThreadCallConfig {
                expr: expr.clone(),
                thread_head: thread_head.clone(),
                arg_spec: ThreadArgSpec::All,
            }),
            [expr, thread_head, spec] => {
                let Some(arg_spec) = parse_thread_arg_spec(spec) else {
                    return Err(ThreadCallNormalizationError::InvalidArgSpec);
                };

                Ok(ThreadCallConfig {
                    expr: expr.clone(),
                    thread_head: thread_head.clone(),
                    arg_spec,
                })
            }
            _ => Err(ThreadCallNormalizationError::InvalidArgCount { actual: args.len() }),
        }
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct EvalReleaseHoldSuspensionFrame;

impl crate::runtime::suspension::TypedFrame for EvalReleaseHoldSuspensionFrame {
    type Input = Expr;
    type Output = Expr;

    fn resume<'resume>(
        self: std::sync::Arc<Self>,
        _session: &mut Session,
        outcome: Result<Expr, EvalError>,
        _token: crate::runtime::suspension::ContinueToken<'resume, Self>,
    ) -> crate::runtime::suspension::TypedAction<Expr> {
        let resumed = match outcome {
            Ok(value) => Ok(value),
            Err(error) => Err(error),
        };
        crate::runtime::suspension::TypedAction::complete(resumed)
    }
}
