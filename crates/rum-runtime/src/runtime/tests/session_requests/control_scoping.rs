use super::*;

/// A late reservation must not be promoted by a refused overlap or an
/// ordinary wake: it stays pending, the plain wait stays plain, and only an
/// accepted cancel lets the next consuming operation adopt and retire the
/// wait. Nothing leaks into a later request.
#[test]
fn late_reservation_survives_a_refused_overlap_without_promotion() {
    let mut session = session_with_test_control_builtins();
    let wait = session
        .eval_request(
            r#"WithCleanup[WithCleanup[{Input["a"], InputString["b"]}, Print["inner"]], Print["outer"]]"#,
        )
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let cancel = session.request_cancel_handle();

    let refused = session.eval_request("scoping404 = 1").unwrap_err();
    assert!(matches!(refused.error, SessionRequestError::Other { .. }));
    assert!(
        session.active_accepted_request.is_none(),
        "a refused overlap must not install the reservation"
    );
    assert!(
        session.pending_accepted_request.borrow().is_some(),
        "the refused overlap must leave the reservation pending"
    );
    assert_eq!(
        session
            .pending_request
            .as_ref()
            .and_then(|request| request.report().owner.as_generation()),
        None,
        "the plain wait must keep its plain owner"
    );

    let repark = session.resume_eval_request_with_input("3").unwrap_err();
    assert!(matches!(
        &repark.error,
        SessionRequestError::InputRequired { request } if request.prompt == "b"
    ));
    assert!(
        session.active_accepted_request.is_none(),
        "an ordinary wake must keep the plain wait plain"
    );
    assert!(session.pending_accepted_request.borrow().is_some());

    cancel.cancel();
    let retired = session.eval_request("scoping404 = 2").unwrap();
    assert_eq!(retired.termination, Some(EvalTerminationReason::Cancelled));
    assert_eq!(retired.prints, ["inner", "outer"]);
    assert!(session.pending_input_request().is_none());
    assert!(session.active_accepted_request.is_none());

    let after = session.eval_request("List[7, ValueQ[scoping404]]").unwrap();
    assert_eq!(after.value.to_string(), "List[7, False]");
}

/// A reservation that no consuming operation adopted binds to the next
/// admitted request once the wait it was taken against has completed: its
/// accepted cancel retires that request at admission with zero guest work,
/// and nothing reaches any request after it.
#[test]
fn uncancelled_reservation_binds_to_the_next_admitted_request() {
    let mut session = session_with_test_control_builtins();
    let wait = session
        .eval_request(r#"WithCleanup[InputString["a"], Print["single"]]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let cancel = session.request_cancel_handle();

    let done = session.resume_eval_request_with_input("done").unwrap();
    assert_eq!(done.value.to_string(), "\"done\"");
    assert_eq!(done.prints, ["single"]);
    assert!(session.active_accepted_request.is_none());
    assert!(session.pending_accepted_request.borrow().is_some());

    cancel.cancel();
    let cancelled = session.eval_request("binding404 = 1").unwrap();
    assert_eq!(
        cancelled.termination,
        Some(EvalTerminationReason::Cancelled)
    );
    assert_eq!(cancelled.prints, Vec::<String>::new());
    let after = session.eval_request("List[7, ValueQ[binding404]]").unwrap();
    assert_eq!(after.value.to_string(), "List[7, False]");
    assert!(session.active_accepted_request.is_none());
}

/// A foreign ticket carrying the same numeric generation as this session's
/// own reservation is rejected by control identity, not by number.
#[test]
fn equal_generation_foreign_ticket_on_another_control_is_rejected() {
    let mut session = session_with_test_control_builtins();
    let foreign_session = session_with_test_control_builtins();
    let foreign = foreign_session.accept_cancellable_request().unwrap();
    let own = session.accept_cancellable_request().unwrap();
    assert_eq!(
        own.generation(),
        foreign.generation(),
        "both fresh sessions reserve their first generation"
    );

    let failure = session.eval_accepted_request(foreign, "1 + 1").unwrap_err();
    assert!(matches!(
        &failure.error,
        SessionRequestError::Other { message } if message.contains("does not belong")
    ));
    assert!(session.active_accepted_request.is_none());

    let response = session.eval_accepted_request(own, "2 + 2").unwrap();
    assert_eq!(response.value.to_string(), "4");
}

/// Terminal cancellation closes the request's debugger epoch: a pause clone
/// obtained before the close can never pause a later request, while the
/// current trigger still can.
#[test]
fn terminal_cancel_closes_the_debugger_epoch_and_stales_pause_clones() {
    let mut session = session_with_test_control_builtins();
    let stale = session.vm_pause_handle().unwrap();
    let accepted = session.accept_cancellable_request().unwrap();
    let cancel = accepted.cancel_handle();
    cancel.cancel();
    let retired = session
        .eval_accepted_request(accepted, "1 + 2")
        .expect("the accepted cancel terminates the request at admission");
    assert_eq!(retired.termination, Some(EvalTerminationReason::Cancelled));

    stale.request_pause();
    let plain = session
        .eval_request("3 + 3")
        .expect("a stale pause clone must not stop a later request");
    assert_eq!(plain.value.to_string(), "6");

    session.vm_pause_handle().unwrap().request_pause();
    let paused = session.eval_request("4 + 4").unwrap_err();
    assert!(matches!(paused.error, SessionRequestError::Paused));
    let resumed = session.resume_paused_vm_request(false).unwrap();
    assert_eq!(resumed.value.to_string(), "8");
}
