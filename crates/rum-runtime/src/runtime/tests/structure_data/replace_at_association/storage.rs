use super::*;

fn args(value: &Expr) -> &SharedArgs {
    let Expr::Call { args, .. } = value else {
        panic!("expected call, got {value}");
    };
    args
}

fn head(value: &Expr) -> &SharedExpr {
    let Expr::Call { head, .. } = value else {
        panic!("expected call, got {value}");
    };
    head
}

#[track_caller]
fn shared(a: &Expr, b: &Expr) {
    assert!(SharedExpr::ptr_eq(head(a), head(b)));
    assert!(SharedArgs::ptr_eq(args(a), args(b)));
}

#[test]
fn edits_share_rule_heads_keys_and_untouched_siblings() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let old = s.lower_text("<|f[k]:>{g[1],2},y:>h[3]|>").unwrap();
    // Compare against the resolved target at the rule-application boundary.
    // Ordinary target evaluation can independently rebuild a literal.
    let run = |s: &mut Session, rule, pos| {
        let paths = s
            .replace_at_positions(&old, &s.lower_text(pos).unwrap())
            .unwrap()
            .unwrap();
        let rule = s.lower_text(rule).unwrap();
        let rules = s.normalize_rewrite_rule_exprs_from_resolved(&rule);
        s.resume_replace_at_after_rule_exprs(old.clone(), paths, rules, vec![])
            .unwrap()
    };
    let new = run(&mut s, "_->9", "{1,2}");
    assert_eq!(
        new.to_string(),
        "Association[RuleDelayed[f[k], List[g[1], 9]], RuleDelayed[y, h[3]]]"
    );
    assert_eq!(
        old.to_string(),
        "Association[RuleDelayed[f[k], List[g[1], 2]], RuleDelayed[y, h[3]]]"
    );
    shared(&args(&old)[1], &args(&new)[1]);
    let (before, after) = (&args(&old)[0], &args(&new)[0]);
    assert!(SharedExpr::ptr_eq(head(before), head(after)));
    shared(&args(before)[0], &args(after)[0]);
    shared(&args(&args(before)[1])[0], &args(&args(after)[1])[0]);
    for (rule, pos) in [
        ("_Rule->bad", "All"),
        ("_->bad", "3"),
        ("_:>(bad/;False)", "1"),
    ] {
        shared(&old, &run(&mut s, rule, pos));
    }
}

#[test]
fn shared_spines_and_position_buffers_respect_limits() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let old = s.lower_text("<|x->{1,2},y:>3|>").unwrap();
    // Detach two outer slots, the two slots of the selected rule, and
    // two more slots only on descent into the inner List.
    for (spec, needed) in [("1", 4), ("{-2,-1}", 6), ("{System`Key[x],2}", 6)] {
        let position = s.lower_text(spec).unwrap();
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
        let limit =
            s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
        s.current_memory_limit = Some(limit);
        s.enforce_active_memory_limit_for_projected_bytes(0)
            .unwrap();
        assert!(matches!(s.replace_at_positions(&old, &position),
            Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit));
        s.current_memory_limit = Some(usize::MAX);
        let paths = s.replace_at_positions(&old, &position).unwrap().unwrap();
        let write =
            |s: &Session| s.store_replace_at_part(old.clone(), &paths[0], Expr::small_integer(9));
        s.resource_limits.generated_element_limit = needed - 1;
        let rejected_limit = match write(&s) {
            Err(EvalError::GeneratedElementLimitExceeded { limit }) => Some(limit),
            Ok(_) => None,
            Err(other) => panic!("unexpected write error {other:?}"),
        };
        assert_eq!(rejected_limit, Some(needed - 1), "shared spine budget");
        s.resource_limits.generated_element_limit = needed;
        let new = write(&s).unwrap();
        assert_eq!(args(&args(&new)[0])[0].to_string(), "x");
        assert_eq!(
            old.to_string(),
            "Association[Rule[x, List[1, 2]], RuleDelayed[y, 3]]"
        );
    }
}

#[test]
fn wide_native_all_keeps_one_path_step_per_value() {
    const WIDTH: usize = 4096;
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let rules = (1..=WIDTH)
        .map(|i| {
            Expr::call(
                system_expr("Rule"),
                vec![Expr::small_integer(i as i64), Expr::small_integer(0)],
            )
        })
        .collect();
    let tree = Expr::call(system_expr("Association"), rules);
    let all = system_expr("All");
    let paths = s.replace_at_positions(&tree, &all).unwrap().unwrap();
    assert_eq!(paths.len(), WIDTH);
    for (i, path) in paths.iter().enumerate() {
        assert_eq!(path.len(), 1);
        assert_eq!(path[0].unsigned_abs(), i + 1);
    }
    let input = SharedArgs::new(vec![tree, s.lower_text("0->9").unwrap(), all]);
    let result = s
        .eval_replace_at(&system_expr("ReplaceAt"), &input)
        .unwrap();
    assert_eq!(args(&result).len(), WIDTH);
    for (i, rule) in args(&result).iter().enumerate() {
        let (key, value) = flat_association_rule_parts(rule).unwrap();
        assert_eq!(key, &Expr::small_integer((i + 1) as i64));
        assert_eq!(value, &Expr::small_integer(9));
    }
}

#[test]
fn long_mixed_path_uses_an_iterative_spine() {
    const DEPTH: usize = 512;
    let _entry = NativeStackEntry::enter();
    let s = Session::new();
    let mut tree = Expr::small_integer(1);
    for _ in 0..DEPTH {
        let rule = Expr::call(system_expr("RuleDelayed"), vec![system_expr("x"), tree]);
        tree = Expr::call(system_expr("Association"), vec![rule]);
        tree = Expr::call(system_expr("List"), vec![tree]);
    }
    let spec = Expr::call(
        system_expr("List"),
        vec![Expr::small_integer(-1); DEPTH * 2],
    );
    let paths = s.replace_at_positions(&tree, &spec).unwrap().unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].len(), DEPTH * 2);
    let new = s
        .store_replace_at_part(tree.clone(), &paths[0], Expr::small_integer(9))
        .unwrap();
    assert_eq!(
        s.replace_at_part(&new, &paths[0]).unwrap(),
        Some(Expr::small_integer(9))
    );
    assert_eq!(
        s.replace_at_part(&tree, &paths[0]).unwrap(),
        Some(Expr::small_integer(1))
    );
}

#[test]
fn a_shorter_edit_elsewhere_does_not_rescan_every_key_for_all() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    for spec in [
        "{{1},{2,2,All}}",
        "{{2,1},{2,2,All}}",
        "{{2,1,0},{2,2,All}}",
    ] {
        let tree = s.lower_text("{f[x],{g[y],<|a->1,b->2,c->3|>}}").unwrap();
        let paths = s
            .replace_at_positions(&tree, &s.lower_text(spec).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(paths.len(), 4);
        let new = s
            .store_replace_at_part(tree, &paths[0], Expr::symbol("h"))
            .unwrap();

        // The planner already validated this owner. A second validation
        // allocates scratch space, while reading an integer needs none.
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
        let limit =
            s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
        s.current_memory_limit = Some(limit);
        s.enforce_active_memory_limit_for_projected_bytes(0)
            .unwrap();
        for (i, path) in paths[1..].iter().enumerate() {
            let value = match s.replace_at_part(&new, path) {
                Ok(Some(part)) => Some(part),
                Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit => None,
                other => panic!("unexpected read {other:?}"),
            };
            assert_eq!(
                value,
                Some(Expr::small_integer(i as i64 + 1)),
                "reused validation for {spec}"
            );
        }
        s.current_memory_limit = None;
    }
}

#[test]
fn a_head_step_does_not_build_a_canonical_rule_vector() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let tree = s.lower_text("Hold[<|{x->1,y:>2}|>]").unwrap();
    let head = s.lower_text("{1,0}").unwrap();
    let entry = s.lower_text("{1,1}").unwrap();
    // Only an entry selection needs two generated canonical slots.
    s.resource_limits.generated_element_limit = 1;
    assert!(matches!(
        s.replace_at_positions(&tree, &entry),
        Err(EvalError::GeneratedElementLimitExceeded { limit: 1 })
    ));
    let paths = s.replace_at_positions(&tree, &head).unwrap().unwrap();
    assert_eq!(paths, [vec![1, 0]]);
    let new = s
        .store_replace_at_part(tree, &paths[0], Expr::symbol("f"))
        .unwrap();
    assert_eq!(
        new.to_string(),
        "Hold[f[List[Rule[x, 1], RuleDelayed[y, 2]]]]"
    );
}
