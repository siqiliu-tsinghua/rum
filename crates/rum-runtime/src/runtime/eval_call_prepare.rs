//! Prepared argument values and the matcher-to-dispatch boundary.
use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};

#[cfg(test)]
mod finalizer_fixture;
#[cfg(test)]
pub(in crate::runtime) use finalizer_fixture::prepared_slot_finalizer_fixture;

#[derive(FrameRootTrace)]
pub(super) struct PreparedCallArguments {
    pub(super) evaluated_args: SharedArgs,
    pub(super) unevaluated_restore: Option<Box<UnevaluatedRestorePlan>>,
}

impl PreparedCallArguments {
    // The existing Legacy wire; typed frames use this same single provider.
    pub(in crate::runtime) fn into_continuation_expr(self) -> Expr {
        let restores = self
            .unevaluated_restore
            .map(|restore| restore.wrappers)
            .unwrap_or_default()
            .into_iter()
            .map(|(position, wrapper)| {
                Expr::call(
                    system_expr("InternalContinuationUnevaluatedRestore"),
                    vec![Expr::integer(BigInt::from(position)), wrapper],
                )
            })
            .collect();
        Expr::call(
            system_expr("InternalContinuationPreparedCallArguments"),
            vec![
                Expr::call_shared(SharedExpr::new(system_expr("List")), self.evaluated_args),
                Expr::call(system_expr("List"), restores),
            ],
        )
    }
}

#[derive(FrameRootTrace)]
pub(super) struct UnevaluatedRestorePlan {
    pub(super) prepared_args: SharedArgs,
    pub(super) wrappers: Vec<(usize, Expr)>,
}

#[cfg(test)]
mod abandonment_tests {
    use super::*;
    use crate::runtime::suspension::AbandonReason;
    use crate::runtime::test_builtins::session_with_test_control_builtins;

    #[test]
    fn abandoning_prepared_arguments_and_restores_skips_remaining_arguments() {
        let mut session = session_with_test_control_builtins();
        let first = session
            .eval_request(
                "hits = 0; f[InputString[\"first\"], Unevaluated[kept], \
                 InputString[\"stop\"], hits++]",
            )
            .unwrap_err();
        assert!(matches!(
            first.error,
            SessionRequestError::InputRequired { request } if request.prompt == "first"
        ));
        let second = session.resume_eval_request_with_input("ready").unwrap_err();
        assert!(matches!(
            second.error,
            SessionRequestError::InputRequired { request } if request.prompt == "stop"
        ));
        assert_eq!(
            session.abandon_pending_suspension(AbandonReason::CancelledRequest),
            AbandonReason::CancelledRequest
        );
        assert!(session.pending_input_request().is_none());
        assert_eq!(session.eval_text("hits").unwrap().value.to_string(), "0");
    }
}

pub(super) fn prepared_call_arguments_from_continuation_expr(
    expr: Expr,
) -> Result<PreparedCallArguments, Expr> {
    let Expr::Call { head, args } = expr else {
        return Err(expr);
    };
    if !is_system_symbol_name(&head, "InternalContinuationPreparedCallArguments") {
        return Err(Expr::Call { head, args });
    }
    let mut parts = args.into_iter();
    let evaluated_expr = parts
        .next()
        .expect("prepared-call continuation stores evaluated arguments");
    let restores_expr = parts
        .next()
        .expect("prepared-call continuation stores Unevaluated wrappers");
    assert!(parts.next().is_none());

    let Expr::Call {
        head: evaluated_head,
        args: evaluated_args,
    } = evaluated_expr
    else {
        panic!("prepared-call arguments should be stored as a List")
    };
    assert!(is_system_symbol_name(&evaluated_head, "List"));
    let Expr::Call {
        head: restores_head,
        args: restores,
    } = restores_expr
    else {
        panic!("prepared-call restore entries should be stored as a List")
    };
    assert!(is_system_symbol_name(&restores_head, "List"));

    let wrappers = restores
        .into_iter()
        .map(|entry| {
            let Expr::Call { head, args } = entry else {
                panic!("prepared-call restore entry should be a call")
            };
            assert!(is_system_symbol_name(
                &head,
                "InternalContinuationUnevaluatedRestore"
            ));
            let mut fields = args.into_iter();
            let position = fields
                .next()
                .as_ref()
                .and_then(expr_as_non_negative_usize)
                .expect("prepared-call restore position should be non-negative");
            let wrapper = fields
                .next()
                .expect("prepared-call restore entry stores its wrapper");
            assert!(fields.next().is_none());
            (position, wrapper)
        })
        .collect::<Vec<_>>();
    let unevaluated_restore = (!wrappers.is_empty()).then(|| {
        Box::new(UnevaluatedRestorePlan {
            prepared_args: evaluated_args.clone(),
            wrappers,
        })
    });
    Ok(PreparedCallArguments {
        evaluated_args,
        unevaluated_restore,
    })
}

impl Session {
    pub(super) fn resume_call_from_prepared_args(
        &mut self,
        head: Expr,
        prepared_args: Vec<Expr>,
    ) -> Result<Expr, EvalError> {
        self.resume_call_from_prepared_args_with_unevaluated_restore(
            head,
            PreparedCallArguments {
                evaluated_args: SharedArgs::new(prepared_args),
                unevaluated_restore: None,
            },
        )
    }

    fn resume_call_from_prepared_args_with_unevaluated_restore(
        &mut self,
        head: Expr,
        prepared: PreparedCallArguments,
    ) -> Result<Expr, EvalError> {
        let plan = self.build_call_dispatch_plan(&head);
        let state = CallDispatchState::from_prepared(self.normalize_call_args_shared(
            &head,
            prepared.evaluated_args,
            plan.attributes,
        ));

        self.resume_call_with_dispatch_plan(head, plan, state, 0, prepared.unevaluated_restore)
    }
}

#[cfg(test)]
const _: fn() = || {
    fn assert_traces<T: FrameRootTrace>() {}
    assert_traces::<PreparedArgumentAccumulator>();
    assert_traces::<UnevaluatedRestorePlan>();
    assert_traces::<PreparedCallArguments>();
};
