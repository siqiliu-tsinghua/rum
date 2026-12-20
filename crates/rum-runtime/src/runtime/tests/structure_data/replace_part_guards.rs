use super::*;

#[test]
fn replacepart_rhs_guards_accept_and_decline_exact_position_forms() {
    let mut session = Session::new();

    for (input, expected) in [
        (
            "ReplacePart[{1, 2, 3}, 1 -> (\"immediate\" /; True)]",
            "List[\"immediate\", 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, 1 -> (\"immediate\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, 1 :> (\"delayed\" /; True)]",
            "List[\"delayed\", 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, 1 :> (\"delayed\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, -1 -> (\"negative\" /; True)]",
            "List[1, 2, \"negative\"]",
        ),
        (
            "ReplacePart[{1, 2, 3}, -1 -> (\"negative\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{{1, 2}, 3}, {1, 2} -> (\"nested\" /; True)]",
            "List[List[1, \"nested\"], 3]",
        ),
        (
            "ReplacePart[{{1, 2}, 3}, {1, 2} -> (\"nested\" /; False)]",
            "List[List[1, 2], 3]",
        ),
        ("ReplacePart[f[a], 0 -> (g /; True)]", "g[a]"),
        ("ReplacePart[f[a], 0 -> (g /; False)]", "f[a]"),
        (
            "ReplacePart[{1, 2, 3}, {{1}, {3}} -> (\"multi\" /; True)]",
            "List[\"multi\", 2, \"multi\"]",
        ),
        (
            "ReplacePart[{1, 2, 3}, {{1}, {3}} -> (\"multi\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, {2 ;; 3} -> (\"span\" /; True)]",
            "List[1, \"span\", \"span\"]",
        ),
        (
            "ReplacePart[{1, 2, 3}, {2 ;; 3} -> (\"span\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, Span[All] -> (\"all\" /; True)]",
            "List[\"all\", \"all\", \"all\"]",
        ),
        (
            "ReplacePart[{1, 2, 3}, Span[All] -> (\"all\" /; False)]",
            "List[1, 2, 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, Span[1, UpTo[2]] -> (\"upto\" /; True)]",
            "List[\"upto\", \"upto\", 3]",
        ),
        (
            "ReplacePart[{1, 2, 3}, Span[1, UpTo[2]] -> (\"upto\" /; False)]",
            "List[1, 2, 3]",
        ),
        ("ReplacePart[f[a], {{}} -> (root /; True)]", "root"),
        ("ReplacePart[f[a], {{}} -> (root /; False)]", "f[a]"),
    ] {
        let outcome = session.eval_text(input).unwrap();
        assert_eq!(outcome.value.to_string(), expected, "{input}");
        assert!(outcome.messages.is_empty(), "{input}");
    }
}

#[test]
fn replacepart_pattern_guards_receive_bindings_and_option_scope() {
    let mut session = session_with_test_control_builtins();
    session
        .eval_text("acceptPosition[2] = True; Options[positionGuard] = {pick -> True}")
        .unwrap();

    assert_eq!(
        session
            .eval_text(
                "{ReplacePart[{a, b, c}, {i_} -> (immediate[i] /; acceptPosition[i])], \
                  ReplacePart[{a, b, c}, {i_} :> (delayed[i] /; acceptPosition[i])], \
                  ReplacePart[{a, b}, {i_, OptionsPattern[positionGuard]} :> \
                    (scoped[i] /; OptionValue[pick])], \
                  ReplacePart[{a, b}, {i_} :> (bad[i] /; 1)]}",
            )
            .unwrap()
            .value
            .to_string(),
        "List[List[a, immediate[2], c], List[a, delayed[2], c], List[scoped[1], scoped[2]], List[a, b]]"
    );
}

#[test]
fn replacepart_declining_later_guard_hands_position_to_earlier_rule() {
    let mut session = Session::new();

    assert_eq!(
        session
            .eval_text("ReplacePart[{1, 2, 3}, {1 -> \"x\", 1 -> (\"y\" /; False)}]",)
            .unwrap()
            .value
            .to_string(),
        "List[\"x\", 2, 3]"
    );
}

#[test]
fn replacepart_contested_guards_run_last_to_first_and_stop_after_acceptance() {
    let mut session = session_with_test_control_builtins();

    assert_eq!(
        session
            .eval_text(
                "order = 0; firstRuns = 0; lastRuns = 0; \
                 declined = ReplacePart[{1, 2, 3}, { \
                   1 :> (\"first\" /; (firstRuns = firstRuns + 1; order = order * 10 + 1; True)), \
                   1 :> (\"last\" /; (lastRuns = lastRuns + 1; order = order * 10 + 2; False))}]; \
                 declinedEvidence = {declined, firstRuns, lastRuns, order}; \
                 order = 0; firstRuns = 0; lastRuns = 0; \
                 accepted = ReplacePart[{1, 2, 3}, { \
                   1 :> (\"first\" /; (firstRuns = firstRuns + 1; order = order * 10 + 1; True)), \
                   1 :> (\"last\" /; (lastRuns = lastRuns + 1; order = order * 10 + 2; True))}]; \
                 {declinedEvidence, {accepted, firstRuns, lastRuns, order}}",
            )
            .unwrap()
            .value
            .to_string(),
        "List[List[List[\"first\", 2, 3], 1, 1, 21], List[List[\"last\", 2, 3], 0, 1, 2]]"
    );
}

#[test]
fn replacepart_evaluates_each_rule_position_guard_at_most_once() {
    let mut session = session_with_test_control_builtins();

    assert_eq!(
        session
            .eval_text(
                "duplicateRuns = 0; \
                 duplicate = ReplacePart[{a, b}, {{1}, {1}} :> \
                   (\"once\" /; (duplicateRuns = duplicateRuns + 1; True))]; \
                 spanRuns = 0; \
                 span = ReplacePart[{a, b, c}, {1 ;; 3} :> \
                   (\"never\" /; (spanRuns = spanRuns + 1; False))]; \
                 {duplicate, duplicateRuns, span, spanRuns}",
            )
            .unwrap()
            .value
            .to_string(),
        "List[List[\"once\", b], 1, List[a, b, c], 3]"
    );
}

#[test]
fn replacepart_guard_acceptance_preserves_raw_delayed_bodies() {
    let mut session = Session::new();
    session.eval_text("delayedBodyRuns = 0").unwrap();

    assert_eq!(
        session
            .eval_text(
                "ReplacePart[Hold[a, b], 1 :> \
                   ((delayedBodyRuns = delayedBodyRuns + 1; raw) /; True)]",
            )
            .unwrap()
            .value
            .to_string(),
        "Hold[CompoundExpression[Set[delayedBodyRuns, Plus[delayedBodyRuns, 1]], raw], b]"
    );
    assert_eq!(
        session
            .eval_text("delayedBodyRuns")
            .unwrap()
            .value
            .to_string(),
        "0"
    );
}

#[test]
fn replacepart_guard_suspension_resumes_same_rule_position_and_plan() {
    let mut session = session_with_test_control_builtins();
    session
        .eval_text("guardResumeRuns = 0; fallbackRuns = 0")
        .unwrap();

    let failure = session
        .eval_request(
            "{ReplacePart[{1, 2}, { \
               1 :> (\"fallback\" /; (fallbackRuns = fallbackRuns + 1; True)), \
               2 -> \"planned\", \
               1 :> (\"guarded\" /; (guardResumeRuns = guardResumeRuns + 1; \
                 MatchQ[InputString[\"replace part guard: \"], \"yes\"]))}], \
             guardResumeRuns, fallbackRuns}",
        )
        .expect_err("ReplacePart rhs guard should suspend for host input");

    match &failure.error {
        SessionRequestError::InputRequired { request } => {
            assert_eq!(request.prompt, "replace part guard: ");
        }
        other => panic!("expected input-required failure, got {other:?}"),
    }

    let response = session
        .resume_eval_request_with_input("no")
        .expect("a declining resumed guard should hand off to the earlier candidate");
    assert_eq!(
        response.value.to_string(),
        "List[List[\"fallback\", \"planned\"], 1, 1]"
    );
}

#[test]
fn replacepart_unguarded_rules_keep_explicit_later_rule_wins_behavior() {
    let mut session = Session::new();

    assert_eq!(
        session
            .eval_text("ReplacePart[{1, 2, 3}, {1 -> \"x\", 1 -> \"y\"}]")
            .unwrap()
            .value
            .to_string(),
        "List[\"y\", 2, 3]"
    );
}

#[test]
fn replacepart_suspended_guard_keeps_only_its_own_option_scope() {
    let mut s = session_with_test_control_builtins();
    let mut result = s.eval_request(
        r#"
        calls=0; Options[positionGuard]={pick:>(calls=calls+1; MatchQ[InputString["pick"], "yes"])};
        {ReplacePart[{a,b}, {
            1:>fallback,
            {i_, OptionsPattern[positionGuard]}:>(chosen[i] /; OptionValue[pick])
        }], calls}"#,
    );
    // Candidates are tested in reverse order, starting with position two.
    for reply in ["yes", "no"] {
        let failure = result.unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::InputRequired {request} if request.prompt == "pick")
        );
        result = s.resume_eval_request_with_input(reply);
    }
    let done = result.unwrap();
    assert_eq!(done.value.to_string(), "List[List[fallback, chosen[2]], 2]");
    assert!(done.messages.is_empty());
    assert!(s.pending_input_request().is_none());
    assert_eq!(
        s.eval_request("OptionValue[pick]")
            .unwrap()
            .value
            .to_string(),
        "OptionValue[pick]"
    );
}

#[test]
fn replacepart_last_matching_spec_owns_the_binding_and_one_guard_attempt() {
    let mut s = session_with_test_control_builtins();
    let result = s
        .eval_request(
            r#"log=0; note[x_] := (log=10*log+x; True);
           {ReplacePart[{a,b,c}, {
              {i_} :> (early[i] /; note[i]),
              {{1},{j_},{-1},{2}} :> (late[j] /; (note[9]; MatchQ[j,1]))
           }],log}"#,
        )
        .unwrap();
    // The pattern supersedes exact 1. Exact -1 and 2 supersede their
    // pattern matches, so neither of their guards has a binding for j.
    assert_eq!(
        result.value.to_string(),
        "List[List[late[1], early[2], early[3]], 99932]"
    );
    assert!(result.messages.is_empty());
}

#[test]
fn replacepart_claims_only_equal_paths_before_resolving_parent_conflicts() {
    let mut s = session_with_test_control_builtins();
    for (heads, expected) in [
        ("True", "List[f[parent, p[c]], 4321]"),
        ("False", "List[f[parent, h[c]], 421]"),
    ] {
        let source = r#"log=0; note[x_] := (log=10*log+x; True);
           {ReplacePart[f[g[a,b],h[c]], {
              {1,-1} :> (x /; note[1]),
              {1} :> (parent /; note[2]),
              {2,0} :> (p /; note[3]),
              {1,2} :> (bad /; (note[4]; False))}, Heads->MODE],log}"#
            .replace("MODE", heads);
        let result = s.eval_request(&source).unwrap();
        assert_eq!(result.value.to_string(), expected);
        assert!(result.messages.is_empty());
    }
}

#[test]
fn replacepart_suspended_matches_and_guard_chains_preserve_claims_and_fallback() {
    check_guard_resume("");
}

#[test]
fn indexed_replacepart_contests_preserve_claims_across_resume_and_cancel() {
    // Eight earlier rules add at least 16 targets. Each position already has
    // an accepting rule, so no guard in this prefix should ever run.
    let earlier = r#"Span[All] :> (wrong /; InputString["unexpected"]),"#.repeat(8);
    check_guard_resume(&earlier);
    check_guard_cancellation(&earlier);
}

fn check_guard_resume(earlier: &str) {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let source = r#"log=0; note[x_] := (log=10*log+x; True);
           probe[x_] := MatchQ[InputString["position"],"ok"];
           {ReplacePart[{a,b,c}, {
             EARLIER
             {i_} :> (early[i] /; note[i]),
             {{-1},{j_?probe}} :> Condition[Condition[late[j],note[j]],
                MatchQ[InputString["guard"],"yes"]]
           }],log}"#
        .replace("EARLIER", earlier);
    let mut result = s.eval_request(&source);
    for (prompt, answer) in [
        ("position", "ok"),
        ("position", "ok"),
        ("position", "ok"),
        ("guard", "yes"),
        ("guard", "no"),
        ("guard", "yes"),
    ] {
        let failure = result.unwrap_err();
        assert_eq!(
            failure.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new(prompt),
            }
        );
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(
        done.value.to_string(),
        "List[List[late[1], early[2], late[3]], 3212]"
    );
    assert!(done.messages.is_empty());
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}

#[test]
fn cancelling_a_guarded_replacepart_discards_the_partially_claimed_plan() {
    check_guard_cancellation("");
}

fn check_guard_cancellation(earlier: &str) {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    s.eval_request("original={a,b}; runs=0; scope=outer")
        .unwrap();
    let accepted = s.accept_cancellable_request().unwrap();
    let cancel = accepted.cancel_handle();
    let source = r#"Block[{scope=inner}, original=ReplacePart[original,{
            EARLIER
            Span[All] :> (fallback /; True),
            1 :> (x /; (runs=runs+1; MatchQ[InputString["guard"],"yes"])),
            2 :> (y /; True)}]]"#
        .replace("EARLIER", earlier);
    let failure = s.eval_accepted_request(accepted, &source).unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("guard"),
        }
    );
    s.assert_maintained_memory_accounting();
    cancel.cancel();
    let stopped = s.resume_eval_request_with_input("yes").unwrap();
    assert_eq!(stopped.termination, Some(EvalTerminationReason::Cancelled));
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
    // The guard's completed assignment survives. Block unwinds and the
    // unfinished assignment to original never publishes a partial plan.
    let next = s
        .eval_request("{original,runs,scope,ReplacePart[original,Span[All]:>(z /; True)]}")
        .unwrap();
    assert_eq!(
        next.value.to_string(),
        "List[List[a, b], 1, outer, List[z, z]]"
    );
}
