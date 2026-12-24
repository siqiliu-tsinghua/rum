//! Once-only delivery by output position, as documented on KernelAdapter.
use super::*;
mod host_buffers;
mod support;
use KernelStreamName::{Stderr, Stdout};
use support::*;

// Promoted from brief-552: keep the exact aggregate stream comparison with
// queued host prints, including its final-host-output control.
#[test]
fn red_worker_streams_match_queued_input() {
    let nested = NestedGet::new();
    for (source, answers) in [
        (nested.source.as_str(), vec!["raw"]),
        (
            "Print[\"prefix\"]; a=Input[\"first: \"]; Print[\"middle\"]; b=InputString[\"second: \"]; {a,b}",
            vec!["6*7", "literal"],
        ),
        (
            "InputString[\"secret: \",FieldMasked->True]",
            vec!["secret"],
        ),
    ] {
        let mut queued = Session::new();
        eval_text(&mut queued, "before=0; after=0");
        for answer in &answers {
            queued.queue_input_response(*answer);
        }
        let HostEvalOutcome::Success(expected) = queued.eval(source) else {
            panic!("queued success")
        };
        let mut session = Session::new();
        eval_text(&mut session, "before=0; after=0");
        let mut adapter = KernelAdapter::new(session);
        let initial = adapter.dispatch_request(request(source));
        let mut done = finish_adapter_execute(&mut adapter, initial);
        let mut streams = String::new();
        for answer in answers {
            assert!(done.reply.is_none());
            assert_eq!(done.stdin.len(), 1, "must actually suspend");
            assert!(adapter.awaiting_stdin());
            assert_eq!(adapter.execution_state(), KernelExecutionState::Busy);
            for out in &done.iopub {
                if let KernelIoPubPayload::Stream(s) = &out.payload {
                    streams.push_str(&s.text);
                }
            }
            adapter
                .handle_input_reply(input_reply(&done.stdin[0], answer))
                .unwrap()
                .unwrap();
            done = wait_for_execute_completion(&mut adapter);
        }
        for out in &done.iopub {
            if let KernelIoPubPayload::Stream(s) = &out.payload {
                streams.push_str(&s.text);
            }
        }
        let result = response(&done);
        let KernelExecuteOutcome::Success(actual) = &result.outcome else {
            panic!("success")
        };
        assert_eq!(actual.value.text, expected.value.text);
        assert_eq!(
            actual.prints, expected.prints,
            "final host outputs match the queued oracle"
        );
        assert_eq!(result.status, KernelReplyStatus::Ok);
        let expected_streams = expected
            .prints
            .iter()
            .map(|p| format!("{p}\n"))
            .collect::<String>();
        assert_eq!(streams, expected_streams);
    }
}

#[test]
fn one_prompt_outputs_match_queued_input() {
    let source = r#"Print["prefix"]; InputString["first: "]; Print["tail"]; 42"#;
    let expected = queued(source, &["answer"], false);
    let mut run = Run::start(source, Session::new());
    run.at_prompt("first: ", &["prefix\n"], &[], false);
    run.answer("answer");
    run.assert_done(&expected, &[(Stdout, "prefix\n"), (Stdout, "tail\n")]);
}

#[test]
fn two_prompts_outputs_match_queued_input() {
    let source = r#"Print["prefix"]; InputString["first: "]; Print["middle"]; InputString["second: "]; Print["tail"]; 42"#;
    let expected = queued(source, &["one", "two"], true);
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("first: ", &["prefix\n"], &[], true);
    run.answer("one");
    run.at_prompt("second: ", &["middle\n"], &[], true);
    run.answer("two");
    run.assert_done(
        &expected,
        &[
            (Stdout, "prefix\n"),
            (Stdout, "middle\n"),
            (Stdout, "tail\n"),
        ],
    );
}

#[test]
fn nested_get_outputs_match_queued_input() {
    let nested = NestedGet::new();
    let expected = queued(&nested.source, &["answer"], true);
    let mut run = Run::start(&nested.source, tracing_session());
    run.at_prompt("nested: ", &["outer-before\n", "inner-before\n"], &[], true);
    run.answer("answer");
    run.assert_done(
        &expected,
        &[
            (Stdout, "outer-before\n"),
            (Stdout, "inner-before\n"),
            (Stdout, "inner-after\n"),
            (Stdout, "outer-after\n"),
        ],
    );
}

#[test]
fn equal_prints_keep_every_occurrence() {
    let source =
        r#"Print["same"]; Print["same"]; InputString["first: "]; Print["same"]; Print["same"]; 42"#;
    let expected = queued(source, &["answer"], false);
    assert_eq!(
        Effects::from_outputs(expected.outputs.clone()).stdout,
        ["same\n"; 4]
    );
    let mut run = Run::start(source, Session::new());
    run.at_prompt("first: ", &["same\n", "same\n"], &[], false);
    run.answer("answer");
    run.assert_done(
        &expected,
        &[
            (Stdout, "same\n"),
            (Stdout, "same\n"),
            (Stdout, "same\n"),
            (Stdout, "same\n"),
        ],
    );
}

#[test]
fn messages_before_and_after_prompt_match_queued_input() {
    let source = r#"notice::same="same"; Message[notice::same]; InputString["first: "]; Message[notice::same]; 42"#;
    let expected = queued(source, &["answer"], false);
    let mut run = Run::start(source, Session::new());
    run.at_prompt("first: ", &[], &["notice::same: same\n"], false);
    run.answer("answer");
    run.assert_done(
        &expected,
        &[
            (Stderr, "notice::same: same\n"),
            (Stderr, "notice::same: same\n"),
        ],
    );
}

#[test]
fn trace_events_match_queued_input() {
    let source = r#"a=1; InputString["first: "]; a=2; InputString["second: "]; a+1"#;
    let expected = queued(source, &["one", "two"], true);
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("first: ", &[], &[], true);
    run.answer("one");
    run.at_prompt("second: ", &[], &[], true);
    run.answer("two");
    run.assert_done(&expected, &[]);
}

#[test]
fn failure_after_resume_matches_queued_input() {
    let source = r#"notice::same="same"; Print["prefix"]; Message[notice::same]; InputString["first: "]; Print["tail"]; Message[notice::same]; Exit[7]"#;
    let expected = queued(source, &["answer"], true);
    assert_eq!(expected.error.as_ref().unwrap().error_name, "Exit");
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("first: ", &["prefix\n"], &["notice::same: same\n"], true);
    run.answer("answer");
    run.assert_done(
        &expected,
        &[
            (Stdout, "prefix\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "tail\n"),
            (Stderr, "notice::same: same\n"),
        ],
    );
}

#[test]
fn interrupt_after_resume_matches_queued_input() {
    let source = r#"notice::same="same"; Print["prefix"]; Message[notice::same]; InputString["first: "]; Print["middle"]; Message[notice::same]; WithCleanup[InputString["second: "]; Print["unreachable"], Print["cleanup"]; Message[notice::same]]"#;
    // Queue the supplied answer; both paths cancel at the same second prompt.
    // Render the queued path's cumulative terminal host outcome once.
    let mut session = tracing_session();
    session.queue_input_response("one");
    let cancel = session.cancel_handle();
    assert!(matches!(
        session.eval_ordered(source).into_outcome(),
        HostEvalOutcome::InputRequired(_)
    ));
    cancel.cancel();
    let expected = KernelAdapter::new(session).execute(KernelExecuteRequest::new(""));
    assert_eq!(expected.error.as_ref().unwrap().error_name, "Cancelled");
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("first: ", &["prefix\n"], &["notice::same: same\n"], true);
    run.answer("one");
    run.at_prompt("second: ", &["middle\n"], &["notice::same: same\n"], true);
    run.interrupt();
    run.assert_done(
        &expected,
        &[
            (Stdout, "prefix\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "middle\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "cleanup\n"),
            (Stderr, "notice::same: same\n"),
            (Stderr, "General::cancel: evaluation cancelled by host\n"),
        ],
    );
}

#[test]
fn cross_family_order_survives_a_segment_boundary() {
    let source = r#"notice::before="before"; Message[notice::before]; InputString["first: "]; Print["tail"]; 42"#;
    let expected = queued(source, &["answer"], true);
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("first: ", &[], &["notice::before: before\n"], true);
    run.answer("answer");
    run.assert_done(
        &expected,
        &[(Stderr, "notice::before: before\n"), (Stdout, "tail\n")],
    );
}

#[test]
fn ordered_interleaving_before_prompt_and_after_deferral() {
    let source = r#"notice::same="same"; Print["x"]; Message[notice::same]; Print["x"]; InputString["one"]; Check[(Message[notice::same]; Print["held"]; InputString["two"];7),19]; Message[notice::same]; Print["x"];42"#;
    let expected = queued(source, &["a", "b"], true);
    let mut run = Run::start(source, tracing_session());
    run.at_prompt("one", &["x\n", "x\n"], &["notice::same: same\n"], true);
    run.answer("a");
    run.at_prompt("two", &[], &[], true);
    run.answer("b");
    run.assert_done(
        &expected,
        &[
            (Stdout, "x\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "x\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "held\n"),
            (Stderr, "notice::same: same\n"),
            (Stdout, "x\n"),
        ],
    );
}

#[test]
fn ordered_rejected_input_both_paths_release_held_print_and_guest_notice() {
    let source = r#"Unprotect[General];General::cancel="evaluation cancelled by host";Print["a"];WithCleanup[Check[(Message[General::stop];Print["b"];InputString["one"];7),19],(Message[General::cancel];Print["tail"])]"#;
    let immediate = queued(source, &[], false);
    let mut envelope = request(source);
    let KernelRequest::Execute(ref mut execute) = envelope.request else {
        panic!("execute request")
    };
    execute.allow_stdin = false;
    let mut adapter = KernelAdapter::new(Session::new());
    let initial = adapter.dispatch_request(envelope);
    let done = finish_adapter_execute(&mut adapter, initial);
    assert!(done.stdin.is_empty());
    let reply = response(&done);
    let wire = Effects::from_outputs(done.iopub.iter().filter_map(|m| match &m.payload {
        KernelIoPubPayload::Stream(s) => Some(KernelOutput::Stream(s.clone())),
        _ => None,
    }));
    for result in [&immediate, reply] {
        assert_eq!(result.error.as_ref().unwrap().error_name, "InputRequired");
        let effects = Effects::from_outputs(result.outputs.clone());
        assert_eq!(effects.streams, wire.streams);
        assert_eq!(
            effects.streams,
            [
                (Stdout, "a\n".to_string()),
                (Stdout, "b\n".to_string()),
                (
                    Stderr,
                    "General::cancel: evaluation cancelled by host\n".to_string()
                ),
                (Stdout, "tail\n".to_string()),
            ]
        );
    }
}
