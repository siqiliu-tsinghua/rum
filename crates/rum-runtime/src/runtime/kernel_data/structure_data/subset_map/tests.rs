use super::*;

#[test]
fn subset_planning_polls_without_admitting_or_consuming_an_owner_proof() {
    let _stack = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let rule = Expr::call(
        system_expr("Rule"),
        vec![Expr::small_integer(1), Expr::small_integer(2)],
    );
    let association = |n| Expr::call(system_expr("Association"), vec![rule.clone(); n]);
    let owner = association(1);
    let Expr::Call { head, args } = &owner else {
        panic!("expected a call")
    };
    let key = CallStabilityCacheKey::new(head, args);
    let all = system_expr("All");
    let cold = session
        .subset_positions_for_builtin(&owner, &all, None)
        .unwrap()
        .unwrap()
        .paths;
    assert_eq!(cold, [[1, BODY]]);
    assert!(!session.has_valid_call_stability_proof_for_key(key));
    assert!(session.cached_expr_is_evaluation_stable(&owner));
    assert!(session.has_valid_call_stability_proof_for_key(key));

    let cancel = session.request_cancel_handle();
    session.activate_pending_accepted_request().unwrap();
    session.begin_top_level_interrupt_budget();
    cancel.cancel();

    // An equal, separately allocated short owner has no proof and no
    // long loop. It calibrates the observer against a route with no poll.
    let other = association(1);
    let short = session
        .subset_positions_for_builtin(&other, &all, None)
        .unwrap()
        .unwrap();
    assert_eq!(short.paths, cold);
    assert!(matches!(
        session.subset_positions_for_builtin(&owner, &all, None),
        Err(EvalError::Cancelled)
    ));
    assert!(session.has_valid_call_stability_proof_for_key(key));

    let wide = association(512);
    assert!(matches!(
        session.subset_positions_for_builtin(&wide, &all, None),
        Err(EvalError::Cancelled)
    ));
    // Even a one-sided rejection scans for potentially expanding bundles.
    assert!(matches!(
        session.subset_positions_for_builtin(
            &wide,
            &Expr::small_integer(-513),
            Some(&[vec![-513]]),
        ),
        Err(EvalError::Cancelled)
    ));
}
