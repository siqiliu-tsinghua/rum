//! A cancellation handle affects only the request/wait generation it belongs
//! to. A refused overlapping evaluation never promotes a late reservation,
//! an ordinary wake keeps a plain wait plain, and no stale handle reaches a
//! later request.
//! Contract: guide/embedding.md, Cancel And Timeout.

use rum_host::{
    HostCancelHandle, HostEvalOutcome, HostSession, HostTerminationReason, HostVmOutcome,
    HostVmSession,
};
use std::cell::Cell;

const NESTED_WAIT: &str = r#"WithCleanup[
    WithCleanup[{Input["a"], InputString["b"]}, Print["inner"]],
    Print["outer"]]"#;
const SIMPLE_WAIT: &str = r#"WithCleanup[InputString["a"], Print["single"]]"#;

fn session() -> HostSession {
    HostSession::new()
}

fn vm_session() -> HostVmSession {
    HostSession::builder().build_suspension_vm()
}

fn assert_input(outcome: &HostEvalOutcome, prompt: &str) {
    match outcome {
        HostEvalOutcome::InputRequired(request) => {
            assert_eq!(request.request.prompt, prompt, "expected prompt {prompt}");
        }
        other => panic!("expected input {prompt}, got {other:?}"),
    }
}

fn assert_cancelled(outcome: &HostEvalOutcome, prints: &[&str]) {
    match outcome {
        HostEvalOutcome::Success(success) => {
            assert_eq!(
                success.termination,
                Some(HostTerminationReason::Cancelled),
                "expected a cancelled outcome, got {success:?}"
            );
            assert_eq!(success.value.text, "TerminatedEvaluation[\"Cancelled\"]");
            assert_eq!(success.prints, prints);
            assert!(
                success
                    .messages
                    .iter()
                    .any(|message| message.tag == "cancel")
            );
        }
        other => panic!("expected a cancelled success, got {other:?}"),
    }
}

fn assert_waiting_refusal(outcome: &HostEvalOutcome) {
    match outcome {
        HostEvalOutcome::Failure(failure) => {
            assert!(failure.message.contains("waiting for host input"));
        }
        other => panic!("expected an overlap refusal, got {other:?}"),
    }
}

fn text(session: &mut HostSession, source: &str) -> String {
    match session.eval(source) {
        HostEvalOutcome::Success(success) => success.value.text,
        other => panic!("read {source} failed: {other:?}"),
    }
}

fn assert_reusable(session: &mut HostSession) {
    assert_eq!(text(session, "7"), "7");
    assert!(session.pending_input_request().is_none());
}

struct CountingReply<'a> {
    calls: &'a Cell<i32>,
    cancel: Option<HostCancelHandle>,
}

impl From<CountingReply<'_>> for String {
    fn from(reply: CountingReply<'_>) -> Self {
        reply.calls.set(reply.calls.get() + 1);
        if let Some(cancel) = reply.cancel {
            cancel.cancel();
        }
        "ran=91".to_string()
    }
}

#[test]
fn late_cancel_before_reply_retires_with_cleanup_and_zero_conversions() {
    let mut session = session();
    assert_input(&session.eval(NESTED_WAIT), "a");
    let cancel = session.cancel_handle();
    cancel.cancel();
    let calls = Cell::new(0);
    let outcome = session.resume_with_input(CountingReply {
        calls: &calls,
        cancel: None,
    });
    assert_cancelled(&outcome, &["inner", "outer"]);
    assert_eq!(calls.get(), 0, "an accepted cancel must convert no reply");
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn refused_overlap_leaves_no_promoted_ticket_and_retires_on_cancel() {
    let mut session = session();
    assert_input(&session.eval(NESTED_WAIT), "a");
    let cancel = session.cancel_handle();
    // The refused overlap must not promote the reservation: the wait stays
    // pending and resumable, and the reservation is not installed as the
    // session's ticket.
    assert_waiting_refusal(&session.eval("ran=1"));
    assert!(session.pending_input_request().is_some());
    cancel.cancel();
    let retired = session.eval("ran=2");
    assert_cancelled(&retired, &["inner", "outer"]);
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn ordinary_wake_keeps_a_plain_wait_plain_and_a_later_cancel_retires_it() {
    let mut session = session();
    assert_input(&session.eval(NESTED_WAIT), "a");
    let cancel = session.cancel_handle();
    // An ordinary wake does not bind the reservation: the wait re-parks
    // plainly at its next prompt.
    assert_input(&session.resume_with_input("3"), "b");
    cancel.cancel();
    let retired = session.eval("ran=2");
    assert_cancelled(&retired, &["inner", "outer"]);
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn early_ticket_survives_a_refused_overlap_and_cancels_only_its_own_wait() {
    let mut session = session();
    let cancel = session.cancel_handle();
    assert_input(&session.eval(NESTED_WAIT), "a");
    assert_waiting_refusal(&session.eval("ran=1"));
    assert!(session.pending_input_request().is_some());
    cancel.cancel();
    let retired = session.eval("ran=2");
    assert_cancelled(&retired, &["inner", "outer"]);
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn conversion_time_cancel_converts_once_and_never_injects_the_reply() {
    for source in [NESTED_WAIT, SIMPLE_WAIT] {
        let mut session = session();
        let cancel = session.cancel_handle();
        assert_input(&session.eval(source), "a");
        let calls = Cell::new(0);
        let outcome = session.resume_with_input(CountingReply {
            calls: &calls,
            cancel: Some(cancel),
        });
        assert_cancelled(&outcome, &[]);
        assert_eq!(calls.get(), 1, "the in-conversion cancel ran once");
        assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
        assert_reusable(&mut session);
    }
}

#[test]
fn late_cancel_inside_conversion_never_injects_the_reply() {
    let mut session = session();
    assert_input(&session.eval(SIMPLE_WAIT), "a");
    let cancel = session.cancel_handle();
    let calls = Cell::new(0);
    let outcome = session.resume_with_input(CountingReply {
        calls: &calls,
        cancel: Some(cancel),
    });
    // The conversion ran once, but the cancel was accepted before the reply
    // was delivered: the wait is never published with the host's answer and
    // instead retires with its cleanup in this same resume.
    assert_eq!(calls.get(), 1);
    assert_cancelled(&outcome, &["single"]);
    // The reservation died with the wait it adopted, so the next request is
    // neither cancelled nor paused.
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn late_cancel_inside_conversion_retires_the_wait_in_the_same_resume() {
    let mut session = session();
    assert_input(&session.eval(NESTED_WAIT), "a");
    let cancel = session.cancel_handle();
    let calls = Cell::new(0);
    let outcome = session.resume_with_input(CountingReply {
        calls: &calls,
        cancel: Some(cancel),
    });
    assert_eq!(calls.get(), 1);
    // The resume itself retires the wait: no re-park at the "b" prompt, the
    // cleanups run inner to outer, and the reply was never parsed into the
    // session.
    assert_cancelled(&outcome, &["inner", "outer"]);
    assert!(session.pending_input_request().is_none());
    assert_eq!(text(&mut session, "ValueQ[ran]"), "False");
    assert_reusable(&mut session);
}

#[test]
fn stale_cancel_handle_after_reset_is_inert() {
    let mut session = session();
    let stale = session.cancel_handle();
    session.reset();
    stale.cancel();
    assert_reusable(&mut session);
    // The rebuilt session's own handle still cancels its own next request.
    let current = session.cancel_handle();
    current.cancel();
    let cancelled = session.eval("resetProbe404 = 1");
    assert_cancelled(&cancelled, &[]);
    assert_eq!(text(&mut session, "ValueQ[resetProbe404]"), "False");
}

#[test]
fn wrong_channel_resume_is_rejected_before_cancellation_handling() {
    let mut session = vm_session();
    let pause = session.pause_handle();
    let cancel = session.cancel_handle();
    pause.request_pause();
    // The request pauses at its first instruction; the input channel is
    // wrong for an instruction pause and must be refused without consuming
    // the accepted cancellation.
    assert!(matches!(
        session.eval("1 + 2"),
        HostVmOutcome::Paused { .. }
    ));
    cancel.cancel();
    assert!(matches!(
        session.resume_with_input("x"),
        HostVmOutcome::Evaluation(HostEvalOutcome::Failure(failure))
            if failure.message.contains("no suspended evaluation")
    ));
    let retired = session.step();
    assert!(matches!(
        retired,
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success))
            if success.termination == Some(HostTerminationReason::Cancelled)
    ));
    assert!(matches!(
        session.eval("7"),
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(success))
            if success.value.text == "7"
    ));
}
