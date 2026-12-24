//! Direct runtime clients, request ownership and output accounting.
use super::*;
use crate::runtime::debug_tools::resources::{
    MemoryOwner,
    occurrence::{Bytes, session_breakdown},
};
use std::mem::size_of;

type ResultView = Ordered<Result<SessionEvalResponse, SessionRequestFailure>>;

fn events(view: &ResultView) -> Vec<&str> {
    view.events()
        .map(|e| match e {
            OutputEvent::Print(line) => line,
            OutputEvent::Message(m) => m.tag.as_str(),
        })
        .collect()
}

fn waiting(view: &ResultView, prompt: &str) {
    assert!(
        matches!(view.outcome(),Err(SessionRequestFailure { error: SessionRequestError::InputRequired{request},.. }) if request.prompt == prompt),
        "{view:?}"
    );
}

const PAUSED: &str =
    r#"Print["pre"];Check[(Message[General::stop];Print["held"];InputString["one"];7),19]"#;

#[test]
fn ordered_source_expr_and_accepted_routes_share_one_report() {
    let dir = TempDirGuard::new("ordered-accepted");
    let path = dir.write("ordered.rum", PAUSED);
    for route in 0..5 {
        let mut s = session_with_test_control_builtins();
        install_test_file_io(&mut s);
        let expr = s.lower_request(PAUSED).unwrap().expr;
        let ticket = s.accept_cancellable_request().unwrap();
        let cancel = ticket.cancel_handle();
        let first = match route {
            0 => s.eval_accepted_ordered_request(ticket, PAUSED),
            1 => s.eval_accepted_expr_ordered_request(ticket, expr),
            2 => s.eval_accepted_script_ordered_request(ticket, PAUSED),
            3 => s.eval_accepted_file_ordered_request(ticket, &path),
            _ => {
                drop(ticket);
                s.eval_expr_ordered_request(expr)
            }
        };
        waiting(&first, "one");
        assert_eq!(first.outcome().output_channels().0, ["pre", "held"]);
        assert_eq!(events(&first), ["pre"]);
        if route < 4 {
            cancel.cancel();
            let rejected = s
                .eval_expr_request(Expr::integer(BigInt::from(0)))
                .unwrap_err();
            assert!(matches!(rejected.error, SessionRequestError::Other { .. }));
            assert!(rejected.prints.is_empty());
            let retired = s.eval_script_ordered_request("Print[999]");
            assert_eq!(events(&retired), ["pre", "held", "cancel"]);
            assert_eq!(
                retired.into_outcome().unwrap().termination,
                Some(EvalTerminationReason::Cancelled)
            );
        } else {
            let done = s.resume_eval_ordered_request_with_input("answer");
            assert_eq!(events(&done), ["pre", "stop", "held"]);
            assert_eq!(done.into_outcome().unwrap().value.to_string(), "19");
        }
        assert!(s.pending_request.is_none());
        assert!(s.pending_input_request().is_none());
        assert_eq!(s.eval_request("7").unwrap().value.to_string(), "7");
    }
}

#[test]
fn ordered_nested_capture_and_test_report_error_release() {
    for report in [false, true] {
        let mut s = session_with_test_control_builtins();
        let body = r#"(Print["in"];Message[General::stop];InputString["one"];Check[(Message[General::stop];Print["in"];InputString["two"];7),0]"#;
        let source = if report {
            format!(r#"Print["out"];TestReport[{{TestCreate[{body};Exit[7]),7]}}]"#)
        } else {
            format!(
                r#"Print["out"];EvaluationData[{body};7),"OutputLog"];Message[General::stop];Print["end"]"#
            )
        };
        let first = s.eval_ordered_request(&source);
        waiting(&first, "one");
        assert_eq!(events(&first), ["out"]);
        let second = s.resume_eval_ordered_request_with_input("1");
        waiting(&second, "two");
        assert_eq!(events(&second), ["out"]);
        let done = s.resume_eval_ordered_request_with_input("2");
        if report {
            assert!(
                matches!(
                    done.outcome(),
                    Err(SessionRequestFailure {
                        error: SessionRequestError::Exit { code: 7 },
                        ..
                    })
                ),
                "{done:?}"
            );
            assert_eq!(events(&done), ["out", "in", "stop", "stop", "in"]);
        } else {
            assert_eq!(events(&done), ["out", "stop", "end"]);
        }
    }
}

#[test]
fn ordered_cancel_provenance_and_cleanup_error() {
    for suppress in [false, true] {
        let mut s = session_with_test_control_builtins();
        let ticket = s.request_cancel_handle();
        let off = if suppress {
            "Off[General::cancel];"
        } else {
            ""
        };
        let first = s.eval_ordered_request(&format!(r#"Message[General::cancel];{off}WithCleanup[InputString["one"],Print["tail"];Message[General::stop];Throw[5]]"#));
        waiting(&first, "one");
        assert_eq!(events(&first), ["cancel"]);
        ticket.cancel();
        let retired = s.eval_ordered_request("999");
        assert_eq!(retired.has_implicit_cancel(), !suppress, "{retired:?}");
        let visible = retired.omit_implicit_cancel();
        assert_eq!(events(&visible), ["cancel", "tail", "stop", "nocatch"]);
    }
}

#[test]
fn ordered_report_has_one_payload_charge_and_capacity_for_each_queue() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(1_000_000_000);
    let cancel = s.request_cancel_handle();
    let first = s.eval_ordered_request(PAUSED);
    waiting(&first, "one");
    let pending = s.pending_request.as_ref().unwrap();
    let report = &pending.report().reported;
    assert_eq!(report.prints, ["pre", "held"]);
    assert!(report.messages.is_empty() && report.trace.is_empty());
    let order = pending.order().unwrap();
    assert_eq!(order.committed.len(), 1);
    assert_eq!(order.prints.len(), 1);
    assert_eq!(size_of::<Occurrence>(), size_of::<usize>());
    let expected = size_of::<PendingRequest>()
        + size_of::<PendingReport>()
        + report.prints.capacity() * size_of::<String>()
        + report.prints.iter().map(String::capacity).sum::<usize>()
        + order.committed.capacity() * size_of::<usize>()
        + (order.messages.capacity() + order.prints.capacity()) * size_of::<Deferred>();
    assert_eq!(
        session_breakdown(&s).field("pending_request"),
        Bytes::Exact(expected)
    );
    assert_eq!(
        s.walked_memory_owner_bytes(MemoryOwner::PendingRequest) as i128 - expected as i128,
        0,
        "Q1 one payload charge"
    );
    cancel.cancel();
    let retired = s.eval_ordered_request("0");
    assert_eq!(events(&retired), ["pre", "held", "cancel"]);
    assert_eq!(s.walked_memory_owner_bytes(MemoryOwner::PendingRequest), 0);
    let retention = s.retention_snapshot().unwrap();
    assert_eq!((retention.bytes, retention.live), (Some(0), 0));
}

#[test]
fn ordered_armed_filter_releases_only_discarded_payload() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(1_000_000_000);
    let view = s.eval_ordered_request(r#"Quiet[(Message[General::stop];Message[First::nofirst];Print["b"];7),First::nofirst];2+2"#);
    assert_eq!(events(&view), ["stop", "b"]);
    assert_eq!(view.into_outcome().unwrap().value.to_string(), "4");
}

mod writer;

fn inspect_resumed_report(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    assert!(s.pending_request.is_none());
    assert_eq!(s.walked_memory_owner_bytes(MemoryOwner::PendingRequest), 0);
    let ledger = s.retention_snapshot().unwrap();
    Ok(Expr::integer(BigInt::from(ledger.bytes.unwrap())))
}

#[test]
fn ordered_resume_keeps_exact_report_charge_while_guest_runs() {
    for armed in [false, true] {
        let mut s = session_with_test_control_builtins();
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "InspectReport",
            "Measures retained bytes inside the resumed segment.",
            inspect_resumed_report,
            MemoryGrowthContract::Incremental,
        ));
        s.resource_limits.eval_memory_limit = armed.then_some(1_000_000_000);
        let first = s.eval_ordered_request(
            r#"Print["x"];Message[General::stop];InputString["one"];InspectReport[]"#,
        );
        waiting(&first, "one");
        let expected = s.walked_memory_owner_bytes(MemoryOwner::PendingRequest)
            - size_of::<PendingRequest>()
            - size_of::<PendingReport>();
        let done = s.resume_eval_ordered_request_with_input("a");
        assert_eq!(events(&done), ["x", "stop"]);
        assert_eq!(
            done.into_outcome().unwrap().value.to_string(),
            expected.to_string(),
            "Q1 in-flight report capacity"
        );
        assert_eq!(s.retention_snapshot().unwrap().live, 0);
    }
}

#[test]
fn ordered_confirm_quiet_releases_original_survivors() {
    let mut s = session_with_test_control_builtins();
    let first = s.eval_ordered_request(r#"Print["out"]; Enclose[ConfirmQuiet[(Message[General::stop];Print["in"];InputString["one"];Message[First::nofirst];Print["in"];InputString["two"];7),First::nofirst,42]];9"#);
    waiting(&first, "one");
    assert_eq!(events(&first), ["out"]);
    let second = s.resume_eval_ordered_request_with_input("a");
    waiting(&second, "two");
    assert_eq!(events(&second), ["out"]);
    let done = s.resume_eval_ordered_request_with_input("b");
    assert_eq!(events(&done), ["out", "stop", "in", "in"]);
    assert_eq!(done.into_outcome().unwrap().value.to_string(), "9");
}

mod empty;
