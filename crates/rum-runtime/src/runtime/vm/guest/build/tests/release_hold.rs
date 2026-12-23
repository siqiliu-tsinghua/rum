use super::*;

mod walk;

#[test]
fn release_hold_native_handler_uses_the_walk_and_typed_resume() {
    let mut s = Session::new();
    let spec = s
        .builtin_dispatch_spec_for_symbol(&Symbol::system("ReleaseHold"))
        .unwrap();
    let handler = spec.handler.unwrap();
    let data = s.lower_text(r#"f[Hold[InputString["inner"]]]"#).unwrap();
    let error = handler(&mut s, &system_expr("ReleaseHold"), &vec![data].into()).unwrap_err();
    assert!(
        matches!(&error,EvalError::InputRequired{request} if request.prompt=="inner"),
        "{error:?}"
    );
    let output = s.resume_suspended_evaluation("done").unwrap();
    assert_eq!(output, s.lower_text(r#"f["done"]"#).unwrap());
    assert!(s.pending_suspension.is_none());
}

#[test]
fn release_hold_vm_requires_a_live_grant_and_pure_capability() {
    let mut s = Session::new();
    s.set_capability_policy(CapabilityPolicy::allow([]));
    let out = s.eval_request("ReleaseHold[1]").unwrap();
    assert_eq!(out.value, system_expr("$Failed"));
    assert_eq!(out.messages.len(), 1);
    assert_eq!(out.messages[0].symbol, "General");
    assert_eq!(
        out.messages[0].text,
        "ReleaseHold is not permitted in this sandbox."
    );
    assert_eq!(out.messages[0].tag, "sandbox");
    let mut s = Session::new();
    let spec = s
        .builtin_dispatch_spec_for_symbol(&Symbol::system("ReleaseHold"))
        .unwrap();
    s.register_builtin(spec);
    let error = s.eval_request("ReleaseHold[Hold[wrote=1]]").unwrap_err();
    assert!(
        matches!(error.error,SessionRequestError::Other{message} if message.contains("ReleaseHold"))
    );
    check(&mut s, "wrote", "wrote");
}

#[test]
fn release_hold_meters_the_parked_preparation_and_tail() {
    let mut s = Session::new_suspension_vm();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = s.eval_request(
        r#"Module[{x=6},ReleaseHold[HoldFirst[f[InputString["b"],x],InputString["a"]]]]"#,
    );
    for prompt in ["a", "b"] {
        let err = result.unwrap_err();
        assert!(
            matches!(&err.error, SessionRequestError::InputRequired {request} if request.prompt==prompt),
            "{err:?}"
        );
        assert_eq!(s.pending_vm_return_slots(), 1);
        assert!(s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension) > 0);
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input("go");
    }
    assert_eq!(
        result.unwrap().value,
        s.lower_text(r#"Sequence[f["go",6],"go"]"#).unwrap()
    );
    assert_eq!(s.engine.active_bytes(), 0);
    assert_eq!(
        s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
        0
    );
    s.assert_maintained_memory_accounting();
}

#[test]
fn release_hold_rechecks_a_grant_after_suspending() {
    let mut s = Session::new_suspension_vm();
    let wait = s
        .eval_request(r#"ReleaseHold[HoldFirst[wrote=1,InputString["before"]]]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let spec = s
        .builtin_dispatch_spec_for_symbol(&Symbol::system("ReleaseHold"))
        .unwrap();
    s.register_builtin(spec);
    let failure = s.resume_eval_request_with_input("go").unwrap_err();
    assert!(
        matches!(failure.error,SessionRequestError::Other{message} if message.contains("ReleaseHold"))
    );
    check(&mut s, "wrote", "wrote");
}
