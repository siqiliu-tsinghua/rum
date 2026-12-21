//! A terminal cancellation closes the retiring request's debugger epoch
//! before its first retirement drain: cleanup never takes a debugger stop or
//! step debit, a latched or mid-drain pause is inert, and clones obtained
//! before the close can never pause a later request.
//! Contract: guide/embedding.md, Experimental VM instruction pauses.

use rum_host::{HostEvalOutcome, HostSession, HostTerminationReason, HostVmOutcome, HostVmSession};
use std::thread;
use std::time::Duration;

fn vm_session() -> HostVmSession {
    HostSession::builder().build_suspension_vm()
}

fn assert_parked(outcome: &HostVmOutcome, prompt: &str) {
    match outcome {
        HostVmOutcome::Evaluation(HostEvalOutcome::InputRequired(request)) => {
            assert_eq!(request.request.prompt, prompt);
        }
        other => panic!("expected input {prompt}, got {other:?}"),
    }
}

fn assert_value(outcome: HostVmOutcome, expected: &str) {
    match outcome {
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success)) => {
            assert_eq!(success.value.text, expected);
            assert_eq!(success.termination, None);
        }
        other => panic!("expected value {expected}, got {other:?}"),
    }
}

fn assert_cancelled(outcome: HostVmOutcome) -> rum_host::HostEvalSuccess {
    match outcome {
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success)) => {
            assert_eq!(
                success.termination,
                Some(HostTerminationReason::Cancelled),
                "expected a cancelled outcome, got {success:?}"
            );
            assert_eq!(success.value.text, "TerminatedEvaluation[\"Cancelled\"]");
            success
        }
        other => panic!("expected a cancelled success, got {other:?}"),
    }
}

fn assert_no_suspended(outcome: HostVmOutcome) {
    match outcome {
        HostVmOutcome::Evaluation(HostEvalOutcome::Failure(failure)) => {
            assert!(failure.message.contains("no suspended evaluation"));
        }
        other => panic!("expected no-suspended failure, got {other:?}"),
    }
}

fn assert_paused(outcome: &HostVmOutcome) {
    assert!(
        matches!(outcome, HostVmOutcome::Paused { .. }),
        "expected an instruction pause, got {outcome:?}"
    );
}

fn tags(success: &rum_host::HostEvalSuccess) -> Vec<String> {
    success
        .messages
        .iter()
        .map(|message| format!("{}::{}", message.symbol, message.tag))
        .collect()
}

/// Parked shapes whose cleanups the terminal retirement must still run.
const SIMPLE: &str = r#"WithCleanup[InputString["p"], Print["cleanup"]]"#;
const NESTED: &str = r#"WithCleanup[
    WithCleanup[InputString["p"], (Print["inner"]; WithCleanup[Input["nest"], Print["nest-clean"]])],
    Print["outer"]]"#;
const ERROR: &str = r#"WithCleanup[WithCleanup[InputString["p"], Throw[7]], Print["outer"]]"#;
const LOOPING: &str = r#"WithCleanup[
    WithCleanup[InputString["p"], (Print["inside"]; While[True, Null])],
    Print["outer"]]"#;

#[test]
fn latched_terminal_cancel_retires_parked_cleanup_waits_without_residue() {
    for (source, prints, expected_tags) in [
        (SIMPLE, &["cleanup"][..], &["General::cancel"][..]),
        (
            NESTED,
            &["inner", "nest-clean", "outer"][..],
            &["General::cancel"][..],
        ),
        (
            ERROR,
            &["outer"][..],
            &["Throw::nocatch", "General::cancel"][..],
        ),
    ] {
        let mut session = vm_session();
        let pause = session.pause_handle();
        let cancel = session.cancel_handle();
        assert_parked(&session.eval(source), "p");
        // The latched pause must die with the request: the retirement still
        // runs every cleanup, parks nothing, and leaves the session reusable.
        pause.request_pause();
        cancel.cancel();
        cancel.cancel();
        let retired = assert_cancelled(session.resume_with_input("dummy"));
        assert_eq!(retired.prints, prints, "{source}");
        assert_eq!(tags(&retired), expected_tags, "{source}");
        assert_value(session.eval("7"), "7");
        assert_no_suspended(session.resume());
    }
}

#[test]
fn pause_signalled_during_the_terminal_drain_is_inert_and_escalation_skips_once() {
    let mut session = vm_session();
    let pause = session.pause_handle();
    let cancel = session.cancel_handle();
    assert_parked(&session.eval(LOOPING), "p");
    cancel.cancel();
    let late_pause = pause;
    let late_cancel = cancel;
    let escaper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        // Both a debugger pause and an escalation land while the retirement
        // drain is running the looping cleanup. The pause belongs to the
        // closed epoch and must never park the cleanup.
        late_pause.request_pause();
        late_cancel.cancel();
    });
    let retired = assert_cancelled(session.resume_with_input("dummy"));
    escaper.join().expect("escaper");
    // The looping cleanup printed once; the escalation stopped it and the
    // remaining outer cleanup was skipped, counted exactly once.
    assert_eq!(retired.prints, ["inside"]);
    let skipped: Vec<&rum_host::HostMessage> = retired
        .messages
        .iter()
        .filter(|message| message.tag == "skipped")
        .collect();
    assert_eq!(skipped.len(), 1);
    assert_eq!(
        skipped[0].text,
        "Pending cleanups skipped because a host interrupt stopped the retirement: 1."
    );
    assert_value(session.eval("7"), "7");
    assert_no_suspended(session.resume());
}

#[test]
fn prearmed_pause_expires_with_the_cancelled_request_and_old_clones_go_stale() {
    let mut session = vm_session();
    let pause = session.pause_handle();
    let cancel = session.cancel_handle();
    pause.request_pause();
    assert_paused(&session.eval("1 + 2"));
    cancel.cancel();
    // The input channel is wrong for an instruction pause: refused before
    // cancellation handling, consuming neither the pause nor the cancel.
    assert_no_suspended(session.resume_with_input("x"));
    assert_cancelled(session.step());
    assert_value(session.eval("7"), "7");
    // The clone obtained before the terminal close can never pause a later
    // request, and a fresh handle still can.
    pause.request_pause();
    assert_value(session.eval("9"), "9");
    session.pause_handle().request_pause();
    assert_paused(&session.eval("10"));
    assert_value(session.resume(), "10");
}

#[test]
fn admission_cancelled_request_closes_the_epoch_for_a_prearmed_pause() {
    let mut session = vm_session();
    let pause = session.pause_handle();
    let cancel = session.cancel_handle();
    pause.request_pause();
    cancel.cancel();
    // Cancelled at admission with zero guest work: the request is cancelled,
    // not paused, and never reaches an instruction.
    let first = session.eval("1 + 1");
    assert!(matches!(
        first,
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success))
            if success.termination == Some(HostTerminationReason::Cancelled)
    ));
    // The idle pre-arm died with the aborted admission: the next request
    // runs instead of pausing.
    assert_value(session.eval("2 + 2"), "4");
}

#[test]
fn refused_overlap_does_not_consume_a_pending_pause() {
    let mut session = vm_session();
    assert_parked(&session.eval(SIMPLE), "p");
    let pause = session.pause_handle();
    pause.request_pause();
    match session.eval("1 + 1") {
        HostVmOutcome::Evaluation(HostEvalOutcome::Failure(failure)) => {
            assert!(failure.message.contains("waiting for host input"));
        }
        other => panic!("expected an overlap refusal, got {other:?}"),
    }
    // The pending pause survives the refusal and stops the resumed request.
    assert_paused(&session.resume_with_input("ok"));
    let done = match session.resume() {
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success)) => success,
        other => panic!("expected completion, got {other:?}"),
    };
    assert_eq!(done.value.text, "\"ok\"");
    assert_value(session.eval("7"), "7");
}

#[test]
fn stepping_preserves_the_owed_stop_across_child_drains() {
    for (source, result) in [
        (
            r#"{Monitor[(Print["body"];1+2),WithCleanup[InputString["d"],Print["clean"]]],InputString["next"]}"#,
            "List[3, \"ok\"]",
        ),
        (
            r#"{Monitor[1+2,0,StepMonitor:>WithCleanup[InputString["event"],Print["evclean"]]],InputString["next"]}"#,
            "List[3, \"ok\"]",
        ),
        (
            r#"{ValueQ[WithCleanup[InputString["d"],Print["rollback"]]],InputString["next"]}"#,
            "List[True, \"ok\"]",
        ),
    ] {
        let mut session = vm_session();
        let pause = session.pause_handle();
        pause.request_pause();
        let mut outcome = session.eval(source);
        let mut steps = 0;
        while matches!(outcome, HostVmOutcome::Paused { .. }) {
            steps += 1;
            assert!(steps < 1000, "stepping did not reach the wait");
            outcome = session.step();
        }
        assert_parked(&outcome, "next");
        // The same handle still pauses the resumed request, and the request
        // then completes normally: the child drains owed no stop.
        pause.request_pause();
        assert_paused(&session.resume_with_input("ok"));
        assert_value(session.resume(), result);
        assert_value(session.eval("7"), "7");
    }
}
