use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;
use crate::runtime::vm::{frames::Frame, machine::probe::with_turn_observer};

// Distinct out-of-order keys ahead of the interesting rules cross the index threshold.
fn rules(tail: &str) -> String {
    let prefix: String = (100..132).rev().map(|n| format!("{n}->0,")).collect();
    format!("{{{prefix}{tail}}}")
}

fn check(s: &mut Session, source: &str, expected: &str) {
    let done = s.eval_request(source).unwrap();
    assert!(done.messages.is_empty(), "{source}: {:?}", done.messages);
    assert_eq!(done.value, s.lower_text(expected).unwrap(), "{source}");
}

#[test]
fn exact_hits_choose_the_first_duplicate_at_each_position() {
    let mut s = session();
    let r = rules("2->20,1->10,2->21,131->22");
    check(
        &mut s,
        &format!("ReplaceAll[{{131,2,1,100,132,2}}, {r}]"),
        "{0,20,10,0,132,20}",
    );
    check(&mut s, &format!("Replace[{{2,2}}, {r}, {{1}}]"), "{20,20}");
    check(&mut s, &format!("ReplaceList[2,{r}]"), "{20,21}");
    check(&mut s, &format!("ReplaceList[2,{r},1]"), "{20}");
    check(&mut s, &format!("ReplaceList[2,{r},0]"), "{}");
    let mixed = rules("2->20, (x_Integer | x_) :> x, 2->21");
    check(&mut s, &format!("ReplaceList[2,{mixed}]"), "{20,2,2,21}");
}

#[test]
fn compiled_atoms_distinguish_contexts_and_use_the_key_inside_a_pattern_wrapper() {
    let mut s = session();
    let r = rules(
        r#"Other`a->1, a->2, "a"->3, 99999999999999999999->4, 1/2->5,
           HoldPattern[7]->6, Verbatim[8]->9, 7->10, 8->11"#,
    );
    check(
        &mut s,
        &format!(r#"ReplaceAll[{{"a",a,Other`a,1/2,7,8,99999999999999999999}},{r}]"#),
        "{3,2,1,5,6,9,4}",
    );
}

#[test]
fn repeated_restarts_at_the_first_rule_and_charges_the_fixed_point_round() {
    let mut s = session();
    let r = rules("2->3,1->2,1->4");
    check(
        &mut s,
        &format!("ReplaceRepeated[{{1}},{r},MaxIterations->3]"),
        "{3}",
    );
    let done = s
        .eval_request(&format!("ReplaceRepeated[{{1}},{r},MaxIterations->2]"))
        .unwrap();
    assert_eq!(
        done.termination,
        Some(EvalTerminationReason::IterationLimit)
    );
    assert_eq!(done.messages.len(), 1);
    assert_eq!(done.messages[0].tag, "iterlim");
}

#[test]
fn repeated_keeps_compiled_keys_when_a_round_changes_a_definition_and_suspends() {
    let mut s = session();
    let r = rules("1->2, key->42, 5->52");
    // The first round rebuilds f[2]. Its evaluation changes key from 3
    // to 5, but the next round must still try the original 3 -> 42.
    let wait = s
        .eval_request(&format!(
            r#"n=0; key=3; f[2] := (n=n+1; InputString["between"]; key=5; {{3,5}});
               {{ReplaceRepeated[f[1],{r}],n,key}}"#
        ))
        .unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("between")
        }
    );
    assert!(s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension) > 0);
    let done = s.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(done.value, s.lower_text("{{42,52},1,5}").unwrap());
    assert!(done.messages.is_empty());
    assert_eq!(
        s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
        0
    );
}

#[test]
fn held_positions_and_changed_heads_preserve_the_original_descent_policy() {
    let mut s = session();
    for name in ["ReplaceAllUnheld", "ReplaceAt"] {
        s.register_vm_fixture(BuiltinSpec::ordinary(
            name,
            "",
            |s, h, _| s.vm_forbidden_native(h, "entered native rewrite builtin"),
            MemoryGrowthContract::Incremental,
        ));
    }
    let r = rules("h->g,1->9,1->8");
    s.eval_request("SetAttributes[h,HoldRest]").unwrap();
    check(&mut s, &format!("ReplaceAll[h[1,1],{r}]"), "g[9,9]");
    check(&mut s, &format!("ReplaceAllUnheld[h[1,1],{r}]"), "g[9,1]");
    check(
        &mut s,
        &format!("ReplaceAt[Hold[1,1,1],{r},{{{{1}},{{3}}}}]"),
        "Hold[9,1,9]",
    );
}

#[test]
fn predicates_and_rhs_guards_run_only_until_the_first_accepted_rule() {
    let mut s = session();
    let r = rules("1->10, x_Integer?accept :> x, 2 :> (22 /; (log=10*log+7;False)), 2->20, 3->30");
    check(
        &mut s,
        &format!(
            "log=0; accept[n_] := (log=10*log+n; MatchQ[n,3]);
             {{ReplaceAll[{{1,2,3}},{r}],log}}"
        ),
        "{{10,20,3},273}",
    );
}

#[test]
fn a_declined_predicate_can_change_normalization_for_the_same_candidate() {
    let mut s = session();
    let r = rules("x_?change :> miss, Verbatim[f[1,2,3]] -> hit");
    check(
        &mut s,
        &format!(
            "n=0; change[x_] := (n=n+1; SetAttributes[f,{{Flat,Orderless}}]; False);
             {{ReplaceAll[f[2,f[3,1]],{r}],n}}"
        ),
        "{hit,1}",
    );
}

#[test]
fn an_exact_call_matches_normalized_arguments_but_a_miss_preserves_held_shape() {
    let mut s = session();
    s.eval_request("SetAttributes[f,{Flat,Orderless}]").unwrap();
    for (tail, expected) in [
        ("3->4, Verbatim[f[1,2,3]] -> 9", "Hold[9]"),
        ("3->4", "Hold[f[4,f[1,2]]]"),
    ] {
        check(
            &mut s,
            &format!("ReplaceAll[Hold[f[3,f[1,2]]],{}]", rules(tail)),
            expected,
        );
    }
}

#[test]
fn traced_exact_rules_keep_the_head_and_argument_event_order() {
    let mut s = session();
    s.enable_tracing(true);
    let r = rules("1->10, f->g, 1->11");
    let done = s
        .eval_request(&format!("ReplaceAll[f[1,2,1],{r}]"))
        .unwrap();
    assert_eq!(done.value, s.lower_text("g[10,2,10]").unwrap());
    let hits: Vec<_> = done
        .trace
        .into_iter()
        .filter_map(|event| match event {
            TraceEvent::RuleApplied {
                source: RuleApplicationSource::ReplaceAll,
                input,
                rule,
                result,
            } => Some((input, rule, result)),
            _ => None,
        })
        .collect();
    let hit = |lhs, rhs| {
        let input = s.lower_text(lhs).unwrap();
        (input.clone(), input, s.lower_text(rhs).unwrap())
    };
    assert_eq!(hits, [hit("f", "g"), hit("1", "10"), hit("1", "10")]);
}

#[test]
fn a_suspended_guard_keeps_its_effects_and_rechecks_the_next_candidate() {
    let mut s = session();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let r =
        rules(r#"x_Integer /; (n=n+1; MatchQ[InputString["gate"],"yes"]) :> value, 1->11, 2->22"#);
    let mut result = s.eval_request(&format!("n=0; value=5; {{ReplaceAll[{{1,2}},{r}],n}}"));
    for answer in ["no", "yes"] {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("gate")
            }
        );
        s.assert_maintained_memory_accounting();
        if answer == "yes" {
            s.store_immediate_symbol_own_value(
                Symbol::new("Global`", "value"),
                Expr::small_integer(7),
            );
        }
        result = s.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(done.value, s.lower_text("{{11,7},2}").unwrap());
    assert!(done.messages.is_empty());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}

#[test]
fn an_observed_exact_scan_can_pause_between_misses_and_resume_or_cancel() {
    let r = rules("1->10,2->11");
    let mut charge = None;
    for cancel in [false, true] {
        let mut s = session();
        let ticket = s.accept_cancellable_request().unwrap();
        let handle = ticket.cancel_handle();
        let mut next = 0;
        let wait = with_turn_observer(
            Box::new(move |m, s| {
                let Some(Frame::Reconstruct(c)) = m.frames.last() else {
                    return Ok(());
                };
                if let Some(Work::Rewrite(Task::Scan(_, 1, i))) = c.work.last() {
                    assert_eq!(*i, next);
                    // Only the turn observer is active before this point.
                    if next == 15 {
                        s.current_memory_limit = Some(usize::MAX);
                        s.note_accounting_arm();
                    }
                    if next == 16 {
                        s.vm_pause_handle().unwrap().request_pause();
                    }
                    next += 1;
                }
                Ok(())
            }),
            || s.eval_accepted_request(ticket, &format!("Replace[{{1}},{r},{{1}}]")),
        );
        assert_eq!(wait.unwrap_err().error, SessionRequestError::Paused);
        assert_eq!(s.engine.active_bytes(), 0);
        s.assert_maintained_memory_accounting();
        let parked = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
        assert!(parked > 0);
        assert_eq!(*charge.get_or_insert(parked), parked);
        if cancel {
            handle.cancel();
        }
        let done = s.resume_paused_vm_request(false).unwrap();
        if cancel {
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        } else {
            assert_eq!(done.value, s.lower_text("{10}").unwrap());
        }
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        s.assert_maintained_memory_accounting();
    }
}
