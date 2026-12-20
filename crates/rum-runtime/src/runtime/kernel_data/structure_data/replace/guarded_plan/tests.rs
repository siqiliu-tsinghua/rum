use super::*;

fn reset_path_counters() {
    PATH_PROBES.set(0);
    MAP_CAPACITY.set(0);
    SLOT_CAPACITY.set(0);
}

#[test]
fn small_planning_freeze_keeps_candidate_indices_and_the_last_pending_spec() {
    use GuardedReplacePartTargetState::{Inactive, PatternCandidate, PendingGuard};

    let mut targets = vec![
        GuardedReplacePartTarget {
            path: vec![1],
            rule_index: 1,
            bindings: SymbolExprMap::default(),
            option_scope: None,
            state: PendingGuard,
        };
        16
    ];
    targets[0].rule_index = 0;
    // A miss and an unresolved match must not supersede the pending winner.
    targets[14].state = Inactive;
    targets[15].state = PatternCandidate;
    reset_path_counters();
    let mut slots = Vec::new();
    let distinct = deduplicate_pending_targets(&mut targets, |slot| slots.push(slot));
    assert_eq!(distinct, 0);
    assert_eq!(MAP_CAPACITY.get(), 0);
    assert_eq!(slots.capacity(), 0);
    assert_eq!(targets[0].state, PendingGuard);
    assert!(targets[1..13].iter().all(|t| t.state == Inactive));
    assert_eq!(targets[13].state, PendingGuard);
    assert_eq!(targets[14].state, Inactive);
    assert_eq!(targets[15].state, PatternCandidate);
}

#[test]
fn tiny_guarded_hit_and_fallback_skip_the_path_index() {
    let mut session = Session::new();
    for (rules, expected, probes) in [
        ("1 :> (1 /; True)", "List[1]", 0),
        ("{1 -> 2, 1 :> (1 /; False)}", "List[2]", 0),
        // One same-rule duplicate, then one earlier rival of an accepted target.
        ("{1 -> 2, {{1},{-1}} :> (1 /; True)}", "List[1]", 2),
    ] {
        reset_path_counters();
        let outcome = session
            .eval_text(&format!("ReplacePart[{{0}}, {rules}]"))
            .unwrap();
        assert_eq!(outcome.value.to_string(), expected);
        assert!(outcome.messages.is_empty());
        assert_eq!(PATH_PROBES.get(), probes, "{rules}");
        assert_eq!(MAP_CAPACITY.get(), 0, "{rules}");
        assert_eq!(SLOT_CAPACITY.get(), 0, "{rules}");
    }
}

fn unique_paths(selector: &str) {
    const WIDTH: usize = 128;
    let mut session = Session::new();
    let tree = format!("{{{}}}", vec!["1"; WIDTH].join(","));
    let expected = format!("List[{}]", vec!["0"; WIDTH].join(", "));
    reset_path_counters();
    let outcome = session
        .eval_text(&format!("ReplacePart[{tree}, {selector} :> (0 /; True)]"))
        .unwrap();
    assert_eq!(outcome.value.to_string(), expected);
    assert!(outcome.messages.is_empty());
    // Count index lookups and explicit scan comparisons, independent of hash collisions.
    let probes = PATH_PROBES.get();
    assert_eq!(probes, WIDTH, "{probes} path probes for {WIDTH} positions");
    assert!(MAP_CAPACITY.get() >= WIDTH);
    assert!(SLOT_CAPACITY.get() >= WIDTH);
}

#[test]
fn unique_exact_targets_take_linear_path_probes() {
    unique_paths("Span[All]");
}

#[test]
fn unique_pattern_targets_take_linear_path_probes() {
    unique_paths("{i_}");
}

#[test]
fn owned_planner_keeps_the_last_binding_and_only_falls_back_on_decline() {
    let mut s = Session::new();
    let Expr::Call { head, args } = s
        .lower_text(
            "ReplacePart[{a,b}, {Span[All] :> early,
             {{1},{j_}} :> (late[j] /; True), 2 :> (bad /; False)}]",
        )
        .unwrap()
    else {
        panic!("expected a call");
    };
    let result = s.eval_replace_part(&head, &args).unwrap();
    assert_eq!(result.to_string(), "List[late[1], late[2]]");
}
