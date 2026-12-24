//! Ordered API from outside the facade. Exercise admission before invoking
//! consumer conversions and check that occurrences borrow the original slots.
use rum_host::{
    ClosurePrintSink, HostEvalOutcome, HostEvalRequest, HostFailureCode, HostOutputEvent,
    HostSession, HostTerminationReason, HostTyped, HostVmOutcome, Ordered,
};
use rum_runtime::{EvalTerminationReason, OutputEvent, Session, SessionRequestError};
use std::{cell::Cell, ptr, time::Duration};

struct Convert<'a>(&'a Cell<usize>);

impl From<Convert<'_>> for HostEvalRequest {
    fn from(value: Convert<'_>) -> Self {
        value.0.set(value.0.get() + 1);
        "Print[3]".into()
    }
}

impl From<Convert<'_>> for String {
    fn from(value: Convert<'_>) -> Self {
        value.0.set(value.0.get() + 1);
        "answer".into()
    }
}

fn rejected(view: Ordered<HostEvalOutcome>) {
    assert_eq!(view.events().count(), 0);
    assert!(
        matches!(view.into_outcome(), HostEvalOutcome::Failure(f) if f.code == HostFailureCode::Other)
    );
}

#[test]
fn conflicts_precede_consumer_conversions() {
    let mut s = HostSession::new();
    let calls = Cell::new(0);
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(|_| {}));
    rejected(s.eval_ordered_with_timeout(Convert(&calls), Duration::ZERO));
    rejected(s.eval_ordered(Convert(&calls)));
    assert_eq!(calls.get(), 0, "conversion on incompatible sink");
    s.clear_print_sink();
    let cancel = s.cancel_handle();
    assert!(matches!(
        s.eval(r#"InputString["wait"]"#),
        HostEvalOutcome::InputRequired(_)
    ));
    cancel.cancel();
    rejected(s.resume_ordered_with_input(Convert(&calls)));
    rejected(s.eval_ordered(Convert(&calls)));
    assert_eq!(calls.get(), 0, "conversion on wrong mode");
    assert!(
        matches!(s.eval("7"), HostEvalOutcome::Success(v) if v.termination == Some(HostTerminationReason::Cancelled))
    );
    assert_eq!(
        s.eval_ordered(Convert(&calls)).event(0),
        Some(HostOutputEvent::Print("3"))
    );
    assert_eq!(calls.get(), 1);
}

const PAIRED: &str = r#"Print["x"];Message[General::stop];Print["x"];Message[General::stop];7"#;

#[test]
fn repeated_occurrences_reference_their_own_channel_slots() {
    let mut host = HostSession::new();
    let result = host.eval_script_ordered(PAIRED);
    let HostEvalOutcome::Success(done) = result.outcome() else {
        panic!("expected script result")
    };
    assert_eq!(result.event_count(), 4);
    for i in 0..2 {
        assert!(
            matches!(result.event(2*i), Some(HostOutputEvent::Print(text)) if ptr::eq(text, done.prints[i].as_str()))
        );
        assert!(
            matches!(result.event(2*i+1), Some(HostOutputEvent::Message(m)) if ptr::eq(m, &done.messages[i]))
        );
    }
    assert_eq!(result, host.eval_ordered(PAIRED));
    assert_eq!(
        host.call_ordered("Print", &[HostTyped::Integer(7)])
            .event(0),
        Some(HostOutputEvent::Print("7"))
    );
    let mut vm = HostSession::builder().build_suspension_vm();
    vm.pause_handle().request_pause();
    let pause = vm.eval_ordered(PAIRED);
    assert!(matches!(pause.outcome(), HostVmOutcome::Paused { .. }));
    let stepped = vm.step_ordered();
    assert!(matches!(stepped.outcome(), HostVmOutcome::Paused { .. }));
    let done = vm.resume_ordered();
    assert!(done.events().eq(result.events()));
    assert_eq!(
        done.into_outcome(),
        HostVmOutcome::Evaluation(result.into_outcome())
    );
}

#[test]
fn accepted_expression_owns_order_through_retirement() {
    let mut s = Session::new();
    rum_stdlib::install_core(&mut s);
    let expr = s
        .lower_request(
            r#"Print["a"];Check[(Message[General::stop];Print["b"];InputString["one"]),19]"#,
        )
        .unwrap()
        .expr;
    let ticket = s.accept_cancellable_request().unwrap();
    let cancel = ticket.cancel_handle();
    let wait = s.eval_accepted_expr_ordered_request(ticket, expr);
    assert!(
        matches!(wait.outcome(), Err(f) if matches!(f.error,SessionRequestError::InputRequired{..}) && f.prints==["a","b"])
    );
    assert_eq!(wait.events().collect::<Vec<_>>(), [OutputEvent::Print("a")]);
    cancel.cancel();
    assert!(matches!(
        s.eval_request("7").unwrap_err().error,
        SessionRequestError::Other { .. }
    ));
    let done = s.eval_ordered_request("Print[3]");
    let value = done.outcome().as_ref().unwrap();
    assert_eq!(value.termination, Some(EvalTerminationReason::Cancelled));
    assert_eq!(value.prints, ["a", "b"]);
    assert_eq!(value.messages.len(), 1);
    assert_eq!(
        done.events_from(wait.event_count()).collect::<Vec<_>>(),
        [
            OutputEvent::Print("b"),
            OutputEvent::Message(&value.messages[0])
        ]
    );
}
