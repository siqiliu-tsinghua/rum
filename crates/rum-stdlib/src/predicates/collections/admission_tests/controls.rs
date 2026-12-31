use super::*;

#[test]
fn arming_inside_the_first_pair_sees_the_matrix() {
    for route in [VM, SAVED] {
        let mut s = installed(None);
        for (n, expected) in [(32, "List[1, 1]"), (1024, "List[blocked, 0]")] {
            let source = format!(
                "seen=0;{{Catch[{route}[Range[{n}],Range[{n}],SameTest->Function[Throw[MemoryConstrained[seen=1,524288,blocked]]]]],seen}}"
            );
            let answer = s.eval_request(&source).unwrap();
            eprintln!("late {route} n={n}: {}", answer.value);
            assert_eq!(answer.value.to_string(), expected, "{route} {n}");
        }
    }
}

#[test]
fn suffix_overrides_and_group_order_include_all_delayed_effects() {
    for route in [VM, SAVED] {
        for limit in [None, Some(AMPLE)] {
            let mut s = installed(limit);
            for (last, value) in [
                ("True &", "True"),
                ("False &", "False"),
                ("Automatic", "False"),
            ] {
                let source = format!(
                    r#"{route}[{{1}},{{2}},SameTest:>(Print["a"];False &),{{SameTest:>(Print["b"];True &),"SameTest":>(Print["c"];False &)}},SameTest:>(Print["d"];{last})]"#
                );
                let answer = s.eval_request(&source).unwrap();
                assert_eq!(answer.prints, ["a", "b", "c", "d"]);
                assert_eq!(answer.value, system_expr(value));
            }
        }
    }
}

#[test]
fn rule_and_sides_vary_independently() {
    for route in [VM, SAVED] {
        let observe = |rule: usize, left: usize, right: usize| {
            let mut s = installed(Some(AMPLE));
            let source = format!(
                r#"{route}[{{"{}"}},{{"{}"}},SameTest->"{}"]"#,
                "l".repeat(left),
                "r".repeat(right),
                "t".repeat(rule)
            );
            assert_eq!(s.eval_request(&source).unwrap().value, system_expr("False"));
            let events = s.test_take_relation_events();
            eprintln!("sizes {route} {rule}/{left}/{right} {events:?}");
            matrix(&events, route)
        };
        let (_, _, _, s, r) = observe(1, 1, 1);
        for (t, l, h) in [(8193, 1, 1), (1, 8193, 1), (1, 1, 8193)] {
            let (_, _, _, next, receipt) = observe(t, l, h);
            assert!(next >= s + 8192);
            assert_eq!(receipt - r, if t > 1 && route == SAVED { 8192 } else { 0 });
        }
    }
}

#[test]
fn matching_threshold_and_greedy_failure_preserve_all_row_major_callbacks() {
    assert_eq!(STACK_MATCHING_THRESHOLD, 16);
    for route in [SAVED, VM] {
        for n in [16, 17] {
            let mut s = installed(None);
            // The first two rows require an augmenting path, then identity.
            let source = format!(
                r#"{route}[Range[{n}],Range[{n}],SameTest->Function[{{i,j}},Print[(i-1)*{n}+j];If[i==1,j<=2,If[i==2,j==1,i==j]]]]"#
            );
            let outcome = s.eval_request(&source).unwrap();
            assert_eq!(outcome.value, system_expr("True"), "{route} {n}");
            assert_eq!(
                outcome.prints,
                (1..=n * n).map(|i| i.to_string()).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn option_wake_moves_one_answer_into_the_resolved_rule() {
    // The empty relation makes no comparator calls. A resumed input only
    // becomes the RHS of one Rule, after a separate delayed option.
    const PREFIX: usize = 65536;
    let run = |limit: usize, len: usize| {
        let mut s = installed(Some(limit));
        let pending = s.eval_request(r#"SavedExactly[{},{},SameTest:>InputString["first"],SameTest:>InputString["value"]]"#).unwrap_err();
        assert!(matches!(
            pending.error,
            SessionRequestError::InputRequired { .. }
        ));
        let pending = s
            .resume_eval_request_with_input(&"a".repeat(PREFIX))
            .unwrap_err();
        assert!(matches!(
            pending.error,
            SessionRequestError::InputRequired { .. }
        ));
        let done = s.resume_eval_request_with_input(&"x".repeat(len)).unwrap();
        let events = s.test_take_relation_events();
        eprintln!(
            "option wake {len} limit={limit} {events:?} {:?}",
            done.termination
        );
        assert!(s.pending_input_request().is_none());
        assert_eq!(s.retention_snapshot().unwrap().bytes, Some(0));
        (events, done)
    };
    const DELTA: usize = 524288;
    let (short, _) = run(AMPLE, 8);
    let (long, _) = run(AMPLE, 8 + DELTA);
    let a = matrix(&short, SAVED);
    let b = matrix(&long, SAVED);
    assert_eq!((b.3 - a.3, b.4 - a.4), (0, DELTA));
    // The earlier input-delivery check has the reply in the VM and as
    // an outgoing value. It does not yet have the second working prefix.
    // Split the difference: allow delivery plus half that prefix, but not
    // two charges for the moved Rule once both prefixes exist.
    let (_, done) = run(b.3 + b.4 + DELTA - PREFIX / 2, 8 + DELTA);
    assert_eq!(done.termination, None);
    assert_eq!(done.value, system_expr("True"));
}

#[test]
fn greedy_scratch_is_released_before_all_five_heap_buffers() {
    // A result-only check cannot distinguish overlapping temporaries.
    let (_, tail) = include_str!("../../collections.rs")
        .split_once("fn has_perfect_same_test_matching(")
        .unwrap();
    let (body, _) = tail
        .split_once("fn augmenting_same_test_matching_with_scratch(")
        .unwrap();
    let disjoint = |source: &str| {
        source
            .split_once("drop(used_rhs);")
            .is_some_and(|(before, after)| {
                before.matches("vec![").count() == 1
                    && before.contains("let mut used_rhs = vec![false; rhs_len]")
                    && after.matches("vec![").count() == 5
                    && [
                        "rhs_matches",
                        "queue",
                        "visited_lhs",
                        "visited_rhs",
                        "predecessor",
                    ]
                    .into_iter()
                    .all(|name| after.contains(&format!("let mut {name} = vec![")))
            })
    };
    assert!(disjoint(body));
    assert!(!disjoint(&body.replace("drop(used_rhs);", "")));
    assert!(!disjoint(&body.replace("drop(used_rhs);", "").replace(
        "let mut queue = vec!",
        "drop(used_rhs); let mut queue = vec!"
    )));
}

#[test]
fn delayed_vm_admission_includes_the_completed_rule() {
    let observe = |first: &str, op: &str| {
        let mut s = installed(Some(AMPLE));
        let source = format!(
            "ContainsExactly[Range[64],Range[64],SameTest{first}StopPair,SameTest{op}StopPair]"
        );
        s.eval_request(&source).unwrap_err();
        let events = s.test_take_relation_events();
        eprintln!("adopting {op}: {events:?}");
        assert_eq!(events[0].0, "vm handler");
        matrix(&events, VM).3 - events[0].3
    };
    // After resolution both cursors own the same rule and capacities.
    assert_eq!(observe("->", ":>"), observe(":>", "->"));
}

#[test]
fn mixed_groups_retain_one_flattened_copy_only_on_entry() {
    let observe = |mixed: bool, len: usize| {
        let mut s = installed(Some(AMPLE));
        let last = if mixed {
            "{SameTest->StopPair}"
        } else {
            "SameTest->StopPair"
        };
        let source = format!(
            r#"SavedExactly[{{}},{{}},SameTest->"{}",{last}]"#,
            "x".repeat(len)
        );
        assert_eq!(s.eval_request(&source).unwrap().value, system_expr("True"));
        let events = s.test_take_relation_events();
        eprintln!("mixed={mixed} len={len}: {events:?}");
        assert_eq!(s.retention_snapshot().unwrap().bytes, Some(0));
        matrix(&events, SAVED).4
    };
    let delta = 8192;
    assert_eq!(observe(false, 1 + delta) - observe(false, 1), delta);
    assert_eq!(observe(true, 1 + delta) - observe(true, 1), 2 * delta);
}
