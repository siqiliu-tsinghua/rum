//! Host-visible boundaries of operand preparation and released evaluation.
use rum_host::{HostEvalOutcome as Outcome, HostSession, HostTerminationReason};

const TWO: &str =
    r#"ReleaseHold[(Print["arg"];InputString["one"];Hold[Print["body"];InputString["two"];7])]"#;

fn wait(outcome: Outcome, prompt: &str, effects: &[&str]) {
    let actual = match &outcome {
        Outcome::InputRequired(input) => Some(input.request.prompt.as_str()),
        _ => None,
    };
    assert_eq!(actual, Some(prompt), "prompt {prompt} in {outcome:?}");
    if let Outcome::InputRequired(input) = outcome {
        assert_eq!(input.prints, effects);
        assert!(input.messages.is_empty(), "{:?}", input.messages);
    }
}

fn done(outcome: &Outcome, value: &str, effects: &[&str]) {
    let Outcome::Success(success) = outcome else {
        panic!("expected {value}, got {outcome:?}");
    };
    assert_eq!(success.termination, None);
    assert!(success.messages.is_empty(), "{:?}", success.messages);
    assert_eq!(success.prints, effects, "effects before {value}");
    assert_eq!(success.value.text, value);
}

fn reusable(session: &mut HostSession) {
    assert!(session.pending_input_request().is_none());
    done(&session.eval("ReleaseHold[Hold[40+2]]"), "42", &[]);
}

#[test]
fn release_hold_reaches_both_waits() {
    for source in [
        TWO,
        r#"ReleaseHold[Evaluate[(Print["arg"];InputString["one"];Hold[Print["body"];InputString["two"];7])]]"#,
    ] {
        let mut s = HostSession::new();
        wait(s.eval(source), "one", &["arg"]);
        wait(s.resume_with_input("a"), "two", &["arg", "body"]);
        let result = s.resume_with_input("b");
        done(&result, "7", &["arg", "body"]);
        let mut queued = HostSession::new();
        queued.queue_input_response("a");
        queued.queue_input_response("b");
        assert_eq!(result, queued.eval(source));
        reusable(&mut s);
    }
}

#[test]
fn release_hold_runs_the_body_once() {
    let mut s = HostSession::new();
    wait(
        s.eval(r#"ReleaseHold[(InputString["prepare"];Hold[Print["once"];17])]"#),
        "prepare",
        &[],
    );
    done(&s.resume_with_input("a"), "17", &["once"]);
    reusable(&mut s);
}

#[test]
fn release_hold_suspends_between_siblings() {
    let mut s = HostSession::new();
    let source = r#"ReleaseHold[{Quiet[{1}[[3]]],Hold[Print["left"];1],Hold[InputString["middle"]],Hold[Print["right"];3]}]"#;
    wait(s.eval(source), "middle", &["left"]);
    done(
        &s.resume_with_input("v"),
        r#"List[Part[List[1], 3], 1, "v", 3]"#,
        &["left", "right"],
    );
    reusable(&mut s);
}

#[test]
fn release_hold_cancels_at_either_wait() {
    for second in [false, true] {
        let mut s = HostSession::new();
        wait(
            s.eval(format!(r#"WithCleanup[{TWO},Print["cleanup"]]"#)),
            "one",
            &["arg"],
        );
        let mut effects = vec!["arg"];
        if second {
            effects.push("body");
            wait(s.resume_with_input("first"), "two", &effects);
        }
        s.cancel_handle().cancel();
        let result = s.resume_with_input("ignored");
        let Outcome::Success(cancelled) = &result else {
            panic!("expected cancellation, got {result:?}");
        };
        assert_eq!(
            cancelled.termination,
            Some(HostTerminationReason::Cancelled)
        );
        effects.push("cleanup");
        assert_eq!(cancelled.prints, effects);
        assert_eq!(cancelled.messages.len(), 1);
        assert_eq!(cancelled.messages[0].tag, "cancel");
        reusable(&mut s);
    }
}

#[test]
fn release_hold_keeps_local_bindings_live_across_both_waits() {
    let mut s = HostSession::new();
    let source = r#"Module[{x=6},ReleaseHold[(InputString["a"];Hold[InputString["b"];x*7])]]"#;
    wait(s.eval(source), "a", &[]);
    wait(s.resume_with_input("go"), "b", &[]);
    done(&s.resume_with_input("go"), "42", &[]);
    done(&s.eval("ValueQ[x]"), "False", &[]);
    reusable(&mut s);
}

#[test]
fn release_hold_errors_unwind_once() {
    for payload in [
        r#"(InputString["a"];Throw[7])"#,
        r#"Hold[InputString["a"];Throw[7]]"#,
    ] {
        let mut s = HostSession::new();
        let source = format!(r#"WithCleanup[ReleaseHold[{payload}],Print["cleanup"]]"#);
        wait(s.eval(source.as_str()), "a", &[]);
        let result = s.resume_with_input("go");
        let Outcome::Failure(error) = &result else {
            panic!("expected uncaught throw, got {result:?}");
        };
        assert!(error.message.contains("uncaught throw: 7"), "{error:?}");
        assert_eq!(error.prints, ["cleanup"]);
        assert_eq!(
            error.messages.iter().filter(|m| m.tag == "nocatch").count(),
            1
        );
        reusable(&mut s);
    }
}

#[test]
fn release_hold_rechecks_arity_after_suspending_preparation() {
    let mut s = HostSession::new();
    wait(
        s.eval(r#"ReleaseHold[InputString["a"],Print["after"]]"#),
        "a",
        &[],
    );
    let result = s.resume_with_input("v");
    let Outcome::Success(out) = &result else {
        panic!("expected arity residual, got {result:?}");
    };
    assert_eq!(out.value.text, r#"ReleaseHold["v", Null]"#);
    assert_eq!(out.prints, ["after"]);
    assert_eq!(out.messages.len(), 1);
    assert_eq!(out.messages[0].tag, "argx");
    reusable(&mut s);
}

#[test]
fn release_hold_waits_for_a_declining_upvalue_before_the_cut() {
    let mut s = HostSession::new();
    let source = r#"TagSetDelayed[t,ReleaseHold[t[x_,y_]]/;(InputString["guard"];False),1];ReleaseHold[t[Quiet[{1}[[3]]],Hold[InputString["body"]]]]"#;
    wait(s.eval(source), "guard", &[]);
    wait(s.resume_with_input("go"), "body", &[]);
    done(
        &s.resume_with_input("ok"),
        r#"t[Part[List[1], 3], "ok"]"#,
        &[],
    );
    reusable(&mut s);
}
