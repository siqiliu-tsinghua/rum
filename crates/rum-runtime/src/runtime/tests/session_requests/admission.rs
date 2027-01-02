//! The four evaluation drivers own admission. Parsing, lowering, raw
//! evaluation, and retirement can also create checkpoints.
use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn bare() -> Session {
    let mut s = Session::with_config(Default::default());
    install_test_file_io(&mut s);
    s.install_option_reentry_domain(&[]);
    assert!(!s.request_admitted);
    s
}

#[track_caller]
fn admitted(s: &mut Session) {
    assert!(s.request_admitted);
    assert!(!s.prepare_standard_core());
}

#[test]
fn each_driver_records_plain_ordered_accepted_and_promoted_admissions() {
    let dir = TempDirGuard::new("admission");
    dir.write("value.rum", "17");
    let file = dir.path().join("value.rum");
    let n = Expr::small_integer(17);
    for driver in ["text", "expr", "script", "file"] {
        for mode in ["plain", "ordered", "accepted", "deferred"] {
            let mut s = bare();
            let result = match mode {
                "ordered" => match driver {
                    "text" => s.eval_ordered_request("17"),
                    "expr" => s.eval_expr_ordered_request(n.clone()),
                    "script" => s.eval_script_ordered_request("17"),
                    _ => s.eval_file_ordered_request(&file),
                }
                .into_outcome(),
                "accepted" => {
                    let ticket = s.accept_cancellable_request().unwrap();
                    assert!(!s.request_admitted);
                    match driver {
                        "text" => s.eval_accepted_request(ticket, "17"),
                        "expr" => s.eval_accepted_expr_request(ticket, n.clone()),
                        "script" => s.eval_accepted_script_request(ticket, "17"),
                        _ => s.eval_accepted_file_request(ticket, &file),
                    }
                }
                _ => {
                    if mode == "deferred" {
                        let _cancel = s.request_cancel_handle();
                        assert!(s.pending_accepted_request.borrow().is_some());
                        assert!(!s.request_admitted);
                    }
                    match driver {
                        "text" => s.eval_request("17"),
                        "expr" => s.eval_expr_request(n.clone()),
                        "script" => s.eval_script_request("17"),
                        _ => s.eval_file_request(&file),
                    }
                }
            };
            let out = result.unwrap();
            assert_eq!(out.value, n, "{driver} {mode}");
            assert!(out.messages.is_empty() && out.prints.is_empty() && out.termination.is_none());
            assert!(s.active_accepted_request.is_none());
            assert!(s.pending_accepted_request.borrow().is_none());
            admitted(&mut s);
        }
    }
}

#[test]
fn checkpoints_and_raw_calls_do_not_count_as_driver_admission() {
    let mut s = bare();
    s.parse_request("17").unwrap();
    s.lower_request("17").unwrap();
    assert!(s.lower_request("f[").is_err());
    assert_eq!(s.eval_text("17").unwrap().value, Expr::small_integer(17));
    assert_eq!(s.eval_script("17").unwrap().value, Expr::small_integer(17));
    assert!(!s.request_admitted);
    assert!(s.prepare_standard_core());
    for restore in [
        Session::restore_snapshot_request,
        Session::eval_snapshot_restore_request,
    ] {
        let mut s = bare();
        assert_eq!(
            restore(&mut s, "17").unwrap().value,
            Expr::small_integer(17)
        );
        assert!(!s.restoring_snapshot);
        admitted(&mut s);
    }
}

#[test]
fn a_refused_overlap_or_retiring_a_raw_wait_does_not_admit_the_new_source() {
    let mut s = bare();
    assert!(s.prepare_standard_core());
    assert!(matches!(
        s.eval_text("InputString[]"),
        Err(EvalError::InputRequired { .. })
    ));
    for result in [
        s.eval_request("17"),
        s.eval_expr_request(Expr::small_integer(17)),
        s.eval_script_request("17"),
        s.eval_file_request("rejected.rum"),
        s.restore_snapshot_request("17"),
    ] {
        assert!(
            matches!(result.unwrap_err().error, SessionRequestError::Other { message }
            if message.contains("cannot start a new evaluation"))
        );
    }
    assert!(!s.request_admitted);
    let ticket = s.accept_cancellable_request().unwrap();
    ticket.cancel_handle().cancel();
    let retired = s.eval_accepted_request(ticket, "17").unwrap();
    assert_eq!(retired.termination, Some(EvalTerminationReason::Cancelled));
    assert!(!s.request_admitted);
    assert!(!s.prepare_standard_core());
}

#[test]
fn ticket_reservation_and_failed_promotion_are_distinct_from_admission() {
    let mut s = bare();
    drop(s.accept_cancellable_request().unwrap());
    assert!(!s.request_admitted);
    assert!(!s.prepare_standard_core());

    let other = bare();
    let mut s = bare();
    let foreign = other.accept_cancellable_request().unwrap();
    assert!(s.eval_accepted_request(foreign, "17").is_err());
    *s.pending_accepted_request.borrow_mut() = Some(other.accept_cancellable_request().unwrap());
    assert!(matches!(s.eval_request("17").unwrap_err().error,
        SessionRequestError::Other { message }
        if message == "accepted request ticket does not belong to this idle session"));
    assert!(!s.request_admitted);
    assert!(s.prepare_standard_core());
    for deferred in [false, true] {
        let mut s = bare();
        let out = if deferred {
            s.request_cancel_handle().cancel();
            s.eval_request("f[")
        } else {
            let ticket = s.accept_cancellable_request().unwrap();
            ticket.cancel_handle().cancel();
            s.eval_accepted_request(ticket, "f[")
        };
        assert_eq!(
            out.unwrap().termination,
            Some(EvalTerminationReason::Cancelled)
        );
        admitted(&mut s);
    }
}

#[test]
fn output_publication_rollback_and_unwind_preserve_the_admission() {
    let mut s = bare();
    assert!(s.prepare_standard_core());
    let before = s.capture_evaluation_rollback_snapshot();
    let published = s.eval_ordered_request("Print[17]");
    assert_eq!(published.event_count(), 1);
    assert_eq!(published.into_outcome().unwrap().prints, ["17"]);
    admitted(&mut s);
    s.restore_evaluation_rollback_snapshot(before);
    admitted(&mut s);

    let mut s = bare();
    assert!(s.prepare_standard_core());
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        |_| panic!("admission sink"),
    )));
    assert!(s.eval_ordered_request("17").into_outcome().is_err());
    assert!(!s.request_admitted);
    let panic = catch_unwind(AssertUnwindSafe(|| s.eval_request("Print[17]"))).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"admission sink"));
    admitted(&mut s);
}
