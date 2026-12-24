//! Suspended Part writes preserve the prepared prefix and the current owner.
use rum_host::{HostEvalOutcome as Outcome, HostSession, HostTerminationReason};

fn wait(result: Outcome, prompt: &str, prints: &[&str]) {
    let Outcome::InputRequired(input) = result else {
        panic!("expected {prompt}, got {result:?}");
    };
    assert_eq!(input.request.prompt, prompt);
    assert_eq!(input.prints, prints);
    assert!(input.messages.is_empty(), "{:?}", input.messages);
}

fn done(result: &Outcome, value: &str, prints: &[&str]) {
    let Outcome::Success(success) = result else {
        panic!("expected {value}, got {result:?}");
    };
    assert_eq!(success.termination, None);
    assert!(success.messages.is_empty(), "{:?}", success.messages);
    assert_eq!(success.prints, prints);
    assert_eq!(success.value.text, value);
}

#[test]
fn both_deliveries_store_the_selected_list_element() {
    let source = r#"a=<|"k"->{1,2}|>;{a[[(Print["s1"];InputString["one"];"k"),(Print["s2"];InputString["two"];1)]]=(Print["rhs"];5),a}"#;
    let mut s = HostSession::new();
    wait(s.eval(source), "one", &["rhs", "s1"]);
    wait(s.resume_with_input("x"), "two", &["rhs", "s1", "s2"]);
    let result = s.resume_with_input("y");
    done(
        &result,
        r#"List[5, Association[Rule["k", List[5, 2]]]]"#,
        &["rhs", "s1", "s2"],
    );
    let mut queued = HostSession::new();
    queued.queue_input_response("x");
    queued.queue_input_response("y");
    assert_eq!(result, queued.eval(source));
    for session in [&mut s, &mut queued] {
        assert!(session.pending_input_request().is_none());
        done(
            &session.eval("a"),
            r#"Association[Rule["k", List[5, 2]]]"#,
            &[],
        );
    }
}

#[test]
fn cancellation_preserves_only_completed_effects() {
    let source = r#"a=<|k->{1}|>;a[[(Print["s1"];InputString["one"];a=<|j->{2}|>;1),(Print["s2"];InputString["two"];1)]]=(Print["r"];InputString["rhs"];9)"#;
    let waits = ["rhs", "one", "two"];
    let effects = ["r", "s1", "s2"];
    for count in 0..=waits.len() {
        let mut s = HostSession::new();
        let mut result = s.eval(source);
        for i in 0..count {
            wait(result, waits[i], &effects[..=i]);
            result = s.resume_with_input("reply");
        }
        let expected = if count == waits.len() {
            done(&result, "9", &effects);
            "Association[Rule[j, List[9]]]"
        } else {
            wait(result, waits[count], &effects[..=count]);
            s.cancel_handle().cancel();
            let outcome = s.resume_with_input("cancel");
            let Outcome::Success(cancelled) = outcome else {
                panic!("expected cancellation, got {outcome:?}");
            };
            assert_eq!(
                cancelled.termination,
                Some(HostTerminationReason::Cancelled)
            );
            assert_eq!(cancelled.prints, &effects[..=count]);
            assert_eq!(cancelled.messages.len(), 1);
            assert_eq!(cancelled.messages[0].tag, "cancel");
            if count == 2 {
                "Association[Rule[j, List[2]]]"
            } else {
                "Association[Rule[k, List[1]]]"
            }
        };
        assert!(s.pending_input_request().is_none());
        done(&s.eval("a"), expected, &[]);
    }
}

#[test]
fn continuation_shaped_user_values_are_stored_verbatim() {
    for rhs in [
        "InternalContinuationNone[]",
        "InternalContinuationSome[5]",
        "InternalContinuationSome[]",
    ] {
        let mut s = HostSession::new();
        wait(
            s.eval(format!(
                r#"swA=<|"k"->{{0}}|>;swA[[(InputString["sweep"];1)]]=System`{rhs}"#
            )),
            "sweep",
            &[],
        );
        done(&s.resume_with_input("go"), rhs, &[]);
        done(
            &s.eval("swA"),
            &format!(r#"Association[Rule["k", {rhs}]]"#),
            &[],
        );
    }
}

#[test]
fn resumed_selection_keeps_the_original_owner_kind_constraint() {
    for (lhs, expected) in [
        (
            r#"Part["a",(InputString["s"];a={2};1)]"#,
            "expected Part assignment owner a to have a current Association value",
        ),
        (
            r#"a[[Key[(InputString["s"];Protect[a];k)]]]"#,
            "Symbol a is Protected.",
        ),
        (
            r#"a[[(InputString["s"];Remove[a];1)]]"#,
            "Part assignment owner a has been removed",
        ),
    ] {
        let mut s = HostSession::new();
        wait(s.eval(format!("a=<|k->0|>;{lhs}=7")), "s", &[]);
        let outcome = s.resume_with_input("go");
        let Outcome::Success(result) = outcome else {
            panic!("expected ordinary failure, got {outcome:?}");
        };
        assert_eq!(result.value.text, "7");
        assert_eq!(result.messages.len(), 1);
        assert_eq!(result.messages[0].symbol, "Set");
        assert_eq!(result.messages[0].text, expected);
    }
}
