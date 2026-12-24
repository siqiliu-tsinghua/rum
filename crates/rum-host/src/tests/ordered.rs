//! Public prefix witnesses. Raw arrays and grouped outputs are independent
//! controls so a failure of the order observer cannot hide a missing payload.
use super::super::*;
use super::common::*;
use std::time::Duration;

const CHECK: &str =
    r#"Print["A"];Check[(Message[General::stop];Print["B"];InputString["one"];7),19]"#;
const INTERLEAVED: &str = r#"Print["A"];Message[General::stop];Print["B"];7"#;

fn events<T: OutputChannels<Message = HostMessage>>(value: &Ordered<T>) -> Vec<&str> {
    let items: Vec<_> = value
        .events()
        .map(|item| match item {
            HostOutputEvent::Print(line) => line,
            HostOutputEvent::Message(message) => &message.tag,
        })
        .collect();
    assert_eq!(items.len(), value.event_count());
    assert!(value.event(items.len()).is_none());
    items
}

fn wait(value: &Ordered<HostEvalOutcome>, prompt: &str) {
    assert!(
        matches!(value.outcome(), HostEvalOutcome::InputRequired(w) if w.request.prompt == prompt),
        "{value:?}"
    );
}

fn conflict(value: &Ordered<HostEvalOutcome>) {
    assert!(
        matches!(value.outcome(), HostEvalOutcome::Failure(e) if e.code == HostFailureCode::Other)
    );
    assert_eq!(value.event_count(), 0);
}

#[test]
fn ordered_original_occurrences_and_legacy_projection() {
    let ordered = HostSession::new().eval_ordered(INTERLEAVED);
    let legacy = HostSession::new().eval(INTERLEAVED);
    assert_eq!(ordered.outcome(), &legacy);
    let success = successful_eval(legacy);
    assert_eq!(success.prints, ["A", "B"]);
    assert_eq!(success.messages.len(), 1);
    assert_eq!(success.outputs[1].kind, HostStructuredOutputKind::Print);
    assert_eq!(events(&ordered), ["A", "stop", "B"], "Q1 emission order");
    assert!(
        matches!(ordered.event(1), Some(HostOutputEvent::Message(m)) if m == &success.messages[0])
    );
    assert_eq!(ordered.into_outcome(), HostEvalOutcome::Success(success));
}

#[test]
fn ordered_equal_values_at_both_waits() {
    let mut s = HostSession::new();
    let first = s.eval_ordered(r#"Print["x"];Message[General::stop];InputString["one"];Message[General::stop];Print["x"];InputString["two"];Print["x"];Message[General::stop];7"#);
    wait(&first, "one");
    assert_eq!(events(&first), ["x", "stop"]);
    let second = s.resume_ordered_with_input("a");
    wait(&second, "two");
    assert_eq!(events(&second), ["x", "stop", "stop", "x"]);
    let done = s.resume_ordered_with_input("b");
    assert_eq!(events(&done), ["x", "stop", "stop", "x", "x", "stop"]);
    assert_eq!(done.events_from(second.event_count()).count(), 2);
    assert_eq!(successful_eval(done.into_outcome()).value.text, "7");
}

#[test]
fn ordered_check_deferred_until_completion_or_cancel() {
    for cancel in [false, true] {
        let mut s = HostSession::new();
        let ticket = s.cancel_handle();
        let first = s.eval_ordered_with_timeout(CHECK, Duration::from_secs(300));
        wait(&first, "one");
        let (prints, messages) = first.outcome().output_channels();
        assert_eq!(prints, ["A", "B"]);
        assert!(messages.is_empty());
        assert_eq!(events(&first), ["A"], "Q1 withheld earlier message");
        conflict(&s.eval_ordered("Print[999]"));
        assert_eq!(
            failed_eval(s.resume_with_input("wrong mode")).code,
            HostFailureCode::Other
        );
        assert_eq!(s.pending_input_request().unwrap().prompt, "one");
        if cancel {
            ticket.cancel();
            assert_eq!(
                failed_eval(s.eval("Print[999]")).code,
                HostFailureCode::Other
            );
            let retired = s.call_ordered("", &[]);
            assert_eq!(events(&retired), ["A", "B", "cancel"]);
            assert!(retired.has_implicit_cancel());
            assert_eq!(
                successful_eval(retired.into_outcome()).termination,
                Some(HostTerminationReason::Cancelled)
            );
        } else {
            let done = s.resume_ordered_with_input("ok");
            assert_eq!(events(&done), ["A", "stop", "B"]);
            assert_eq!(successful_eval(done.into_outcome()).value.text, "19");
        }
        assert_eq!(events(&s.eval_ordered("Print[42]")), ["42"]);
    }
}

#[test]
fn ordered_two_pause_filters_and_empty_mark() {
    for (source, first, second, done) in [
        (
            r#"Print["a"];Quiet[(Message[General::stop];Print["b"];InputString["one"];Message[General::stop];Print["c"];InputString["two"];9),First::nofirst]"#,
            &["a"][..],
            &["a"][..],
            &["a", "stop", "b", "stop", "c"][..],
        ),
        (
            r#"Print["a"];Check[(Print["b"];InputString["one"];Message[General::stop];Print["c"];InputString["two"];9),0]"#,
            &["a", "b"],
            &["a", "b"],
            &["a", "b", "stop", "c"],
        ),
        (
            r#"Print["a"];Check[(Message[General::stop];Print["b"];InputString["one"];Quiet[(Message[General::stop];Print["c"];InputString["two"];9)]),0]"#,
            &["a"],
            &["a"],
            &["a", "stop", "b", "c"],
        ),
        (
            r#"Print["a"];Quiet[(Message[General::stop];Print["b"];InputString["one"];Print["c"];InputString["two"];9)]"#,
            &["a"],
            &["a"],
            &["a", "b", "c"],
        ),
    ] {
        let mut s = HostSession::new();
        let a = s.eval_ordered(source);
        wait(&a, "one");
        assert_eq!(a.outcome().output_channels().0, ["a", "b"]);
        assert_eq!(events(&a), first, "Q1 empty capture mark");
        let b = s.resume_ordered_with_input("1");
        wait(&b, "two");
        assert_eq!(b.outcome().output_channels().0, ["a", "b", "c"]);
        assert_eq!(events(&b), second);
        let c = s.resume_ordered_with_input("2");
        assert_eq!(events(&c), done);
        let mut queued = HostSession::new();
        queued.queue_input_response("1");
        queued.queue_input_response("2");
        assert_eq!(c, queued.eval_ordered(source));
    }
}

#[test]
fn ordered_selective_filter_does_not_restamp_survivors() {
    let mut s = HostSession::new();
    let out = s.eval_ordered(r#"Print["a"];Quiet[(Message[General::stop];Message[First::nofirst];Print["b"];7),First::nofirst]"#);
    let (prints, messages) = out.outcome().output_channels();
    assert_eq!(prints, ["a", "b"]);
    assert_eq!(
        messages.iter().map(|m| m.tag.as_str()).collect::<Vec<_>>(),
        ["stop"]
    );
    assert_eq!(
        events(&out),
        ["a", "stop", "b"],
        "Q1 original survivor stamp"
    );
}

#[test]
fn ordered_typed_timeout_and_batch() {
    let mut s = HostSession::new();
    successful_eval(
        s.eval(r#"f[x_]:=(Print[x];Message[General::stop];InputString["one"];Print[x];x)"#),
    );
    let wait_call = s.call_ordered("f", &[HostTyped::Integer(23)]);
    wait(&wait_call, "one");
    assert_eq!(events(&wait_call), ["23", "stop"]);
    assert_eq!(
        events(&s.resume_ordered_with_input("go")),
        ["23", "stop", "23"]
    );
    let ticket = s.cancel_handle();
    let script = s.eval_script_ordered(
        "Print[1]\nMessage[General::stop]\nPrint[2]\nInputString[\"one\"]\nPrint[3]",
    );
    wait(&script, "one");
    assert_eq!(events(&script), ["1", "stop", "2"]);
    conflict(&s.resume_ordered_with_input("no"));
    ticket.cancel();
    assert_eq!(
        events(&s.eval_ordered("Print[3]")),
        ["1", "stop", "2", "cancel"]
    );
    let timeout = s.eval_ordered_with_timeout("Do[x=1,50000000]", Duration::ZERO);
    assert_eq!(
        successful_eval(timeout.into_outcome()).termination,
        Some(HostTerminationReason::TimeConstraint)
    );
    assert_eq!(events(&s.eval_ordered("Print[8]")), ["8"]);
}

mod lifecycle;
