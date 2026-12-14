use super::*;

#[test]
fn panic_after_a_real_wake_unwinds_memory_reap_and_bindings_in_order() {
    use rum_runtime::kernel_api::ClosurePrintSink;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let mut s = session(true);
    s.enable_tracing(false);
    s.eval_request("x=19;cleanup=0").unwrap();
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        |line| {
            if line == "trip" {
                panic!("wake print sink trip");
            }
        },
    )));
    let stop = s
        .eval_request(
            r#"Block[{x=7},MemoryConstrained[
            Reap[WithCleanup[Sow[x];InputString["first"];Print["trip"];x=81,cleanup=1]],
            1000000000]]"#,
        )
        .unwrap_err();
    assert!(matches!(
        stop.error,
        SessionRequestError::InputRequired { .. }
    ));
    assert!(s.active_memory_limit().is_some());
    let shadow = s.accounting_shadow().unwrap();
    let panic =
        catch_unwind(AssertUnwindSafe(|| s.resume_eval_request_with_input("a"))).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"wake print sink trip"));
    s.clear_print_sink();
    let after = shadow.snapshot();
    assert!(after.pushes > 0);
    assert_eq!(after.pushes, after.pops);
    assert_eq!(after.live, 0);
    assert!(s.active_memory_limit().is_none());
    assert!(s.accounting_context().is_none());
    assert!(s.pending_input_request().is_none());
    // Inspect kernel state after unwinding. An embedding host separately
    // poisons its handle on panic and must follow the host recovery contract.
    assert_eq!(
        s.eval_text("{x,cleanup,Reap[Sow[43]]}")
            .unwrap()
            .value
            .to_string(),
        "List[19, 0, List[43, List[List[43]]]]"
    );
}

#[test]
fn panicking_reply_and_cleanup_retire_unrun_scopes_without_guest_effects() {
    use rum_runtime::kernel_api::ClosurePrintSink;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    struct Trap;
    impl From<Trap> for String {
        fn from(_: Trap) -> String {
            panic!("reply trip")
        }
    }
    for compound in [false, true] {
        for cancel in [false, true] {
            let mut s = session(true);
            s.enable_tracing(false);
            s.eval_request("x=31;after=0; outer=0").unwrap();
            s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
                |line| {
                    if line == "trip" {
                        panic!("drain trip");
                    }
                },
            )));
            let body = if compound {
                r#"Input["wait"]; after=1"#
            } else {
                r#"InputString["wait"]"#
            };
            let ticket = s.accept_cancellable_request().unwrap();
            let stop = ticket.cancel_handle();
            let wait = s
                .eval_accepted_request(
                    ticket,
                    &format!(
                        r#"Block[{{x=88}},MemoryConstrained[Reap[
                    WithCleanup[WithCleanup[{body},Print["trip"]],outer=7]],1000000000]]"#
                    ),
                )
                .unwrap_err();
            assert!(matches!(
                wait.error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(s.pending_input_request().unwrap().prompt, "wait");
            let token = s.accounting_shadow().unwrap();
            assert_eq!(s.active_memory_limit(), Some(1000000000));
            let failure = catch_unwind(AssertUnwindSafe(|| {
                if cancel {
                    stop.cancel();
                    let _ = s.finish_cancelled_pending_evaluation_request();
                } else {
                    let _ = s.resume_eval_request_with_input(Trap);
                }
            }))
            .unwrap_err();
            let expected = if cancel { "drain trip" } else { "reply trip" };
            assert_eq!(failure.downcast_ref::<&str>(), Some(&expected));
            s.clear_print_sink();
            assert!(s.pending_input_request().is_none());
            assert_eq!(token.snapshot().live, 0);
            assert!(s.active_memory_limit().is_none());
            assert_eq!(
                s.eval_text("{x,after,outer}").unwrap().value.to_string(),
                "List[31, 0, 0]"
            );
            println!("panic scope compound={compound} cancel={cancel} restored");
        }
    }
}
