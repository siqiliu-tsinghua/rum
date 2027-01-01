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
    map_at_proofs_and_misses();
    map_at_bundle_budgets();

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
    // The delayed path can install its operator at the leaf without a callback.
    let crate::kernel_api::MapAtPlan::Paths(visits) =
        s.map_at_positions_for_builtin(&tree, &spec).unwrap()
    else {
        panic!("expected an association value path");
    };
    assert_eq!(visits.len(), 1);
    assert_eq!(visits[0].capacity(), DEPTH * 2);
    let (mapped, call) = visits[0]
        .prepare(&s, tree.clone(), &Expr::symbol("f"))
        .unwrap();
    assert!(call.is_none());
    assert_eq!(
        s.replace_at_part(&mapped, &paths[0]).unwrap(),
        Some(Expr::call(Expr::symbol("f"), vec![Expr::small_integer(1)]))
    );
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
        let crate::kernel_api::MapAtPlan::Paths(visits) = s
            .map_at_positions_for_builtin(&tree, &s.lower_text(spec).unwrap())
            .unwrap()
        else {
            panic!("missing MapAt visits for {spec}");
        };
        assert_eq!(visits.len(), 4);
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
            let (_, call) = visits[i + 1]
                .prepare(&s, new.clone(), &Expr::symbol("f"))
                .unwrap();
            assert_eq!(call.unwrap().to_string(), format!("f[{}]", i + 1));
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

// A live positive proof avoids the distinct-key set. Cold lookalikes sharing
// only half the call identity, stale entries and negative verdicts must pay.
fn map_at_proofs_and_misses() {
    use crate::kernel_api::MapAtPlan;
    let mut s = Session::new();
    let rules = (1..=512)
        .map(|i| {
            Expr::call(
                system_expr("Rule"),
                vec![Expr::small_integer(i), Expr::small_integer(i)],
            )
        })
        .collect();
    let tree = Expr::call(system_expr("Association"), rules);
    let other_head = Expr::call_with_shared_args(system_expr("Association"), args(&tree).clone());
    let other_args = Expr::Call {
        head: head(&tree).clone(),
        args: SharedArgs::new(args(&tree).to_vec()),
    };
    let key = CallStabilityCacheKey::new(head(&tree), args(&tree));
    let last = Expr::small_integer(-1);
    let hit = |s: &Session| {
        matches!(
            s.map_at_positions_for_builtin(&tree, &last),
            Ok(MapAtPlan::Paths(paths)) if paths.len() == 1
        )
    };
    assert!(hit(&s));
    assert!(!s.has_valid_call_stability_proof_for_key(key));
    assert!(s.cached_expr_is_evaluation_stable(&tree));
    assert!(s.has_valid_call_stability_proof_for_key(key));

    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let baseline =
        s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
    let limit = baseline + args(&tree).len() * size_of::<&Expr>() - 1;
    s.current_memory_limit = Some(limit);
    s.enforce_active_memory_limit_for_projected_bytes(0)
        .unwrap();
    let needs_index = |s: &Session, owner: &Expr| {
        matches!(
            s.map_at_positions_for_builtin(owner, &last),
            Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit
        )
    };
    assert!(hit(&s), "reuse the live proof");
    // Exercise the common selector walk under the same cap as the direct
    // numeric step. Both steps reach the exact proven owner.
    let held_proven = Expr::call(system_expr("Hold"), vec![tree.clone()]);
    for (owner, selector) in [
        (&tree, "System`Span[-1,-1]"),
        (&tree, "System`Key[512]"),
        (&held_proven, "{1,-1}"),
        (&held_proven, "{1,System`Key[512]}"),
    ] {
        let spec = s.lower_text(selector).unwrap();
        assert!(
            matches!(
                s.map_at_positions_for_builtin(owner, &spec),
                Ok(MapAtPlan::Paths(paths)) if paths.len() == 1
            ),
            "reuse the live proof for {selector}"
        );
    }
    assert!(s.has_valid_call_stability_proof_for_key(key));
    assert!(needs_index(&s, &other_head));
    assert!(needs_index(&s, &other_args));
    // A proven sibling must not lend the shortcut to a different head
    // or arguments while expanding a group from the very same walk.
    let pair_spec = s.lower_text("{System`All,-1}").unwrap();
    for other in [&other_head, &other_args] {
        let pair = Expr::call(system_expr("Hold"), vec![tree.clone(), other.clone()]);
        assert!(matches!(
            s.map_at_positions_for_builtin(&pair, &pair_spec),
            Err(EvalError::MemoryConstraintExceeded { limit: n }) if n == limit
        ));
    }

    // A non-expanding physical width can reject a signed miss even with
    // no proof. Keep the original owner of the failing step for partw.
    let held = Expr::call(system_expr("Hold"), vec![other_args.clone()]);
    for (owner, spec, signed) in [
        (&other_args, "513", 513),
        (&other_args, "{-513}", -513),
        (&held, "{1,-513}", -513),
    ] {
        let spec = s.lower_text(spec).unwrap();
        let MapAtPlan::Missing { part, target } =
            s.map_at_positions_for_builtin(owner, &spec).unwrap()
        else {
            panic!("expected missing part {signed}");
        };
        assert_eq!(part, signed);
        shared(&target, &other_args);
    }
    let min = Expr::small_integer(isize::MIN as i64);
    assert!(matches!(
        s.map_at_positions_for_builtin(&other_args, &min),
        Ok(MapAtPlan::Missing {
            part: isize::MIN,
            ..
        })
    ));
    // Vary only the cached verdict, preserving identity and generation.
    let positive = s.call_stability_cache[&key].clone();
    let mut negative = positive.clone();
    negative.stable = false;
    assert!(!s.call_stability_cache.insert(key, negative));
    assert!(needs_index(&s, &tree), "recheck a negative verdict");
    assert!(!s.call_stability_cache.insert(key, positive));
    assert!(hit(&s));
    s.call_stability_generation += 1;
    assert!(s.call_stability_cache.contains_key(&key));
    assert!(!s.has_valid_call_stability_proof_for_key(key));
    assert!(needs_index(&s, &tree), "recheck stale proofs");
    s.current_memory_limit = None;

    let short = Expr::call(system_expr("Association"), vec![args(&tree)[0].clone()]);
    assert!(s.cached_expr_is_evaluation_stable(&short));
    let cold = Expr::call(system_expr("Association"), vec![args(&tree)[0].clone()]);
    let cancel = s.request_cancel_handle();
    s.activate_pending_accepted_request().unwrap();
    s.begin_top_level_interrupt_budget();
    cancel.cancel();
    assert!(matches!(
        s.map_at_positions_for_builtin(&cold, &Expr::small_integer(-2)),
        Ok(MapAtPlan::Missing { part: -2, .. })
    ));
    assert!(matches!(
        s.map_at_positions_for_builtin(&short, &last),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        s.map_at_positions_for_builtin(&other_args, &Expr::small_integer(-513)),
        Err(EvalError::Cancelled)
    ));
    let zeros = Expr::call(system_expr("List"), vec![Expr::small_integer(0); 512]);
    assert!(matches!(
        s.map_at_positions_for_builtin(&last, &zeros),
        Err(EvalError::Cancelled)
    ));
}

fn map_at_bundle_budgets() {
    use crate::kernel_api::MapAtPlan;
    let mut s = Session::new();
    for source in [
        "System`Association[{a->1,b->2}]",
        "System`Association[System`Association[a->1,b->2]]",
    ] {
        let owner = s.lower_text(source).unwrap();
        s.resource_limits.generated_element_limit = 1;
        let held = Expr::call(system_expr("Hold"), vec![owner.clone()]);
        for (target, selector) in [
            (&owner, "0"),
            (&owner, "System`Key[a]"),
            (&held, "{1,System`Key[a]}"),
        ] {
            let spec = s.lower_text(selector).unwrap();
            let plan = s.map_at_positions_for_builtin(target, &spec);
            assert!(
                matches!(plan, Ok(MapAtPlan::Paths(paths)) if paths.len() == 1),
                "{source} {selector}"
            );
        }
        // A first explicit miss must win before a later expansion can
        // exhaust the generation limit or invoke a callback.
        let pair = Expr::call(
            system_expr("Hold"),
            vec![Expr::small_integer(1), owner.clone()],
        );
        let paths = s.lower_text("{{1,-1},{2,2}}").unwrap();
        assert!(matches!(
            s.map_at_positions_for_builtin(&pair, &paths),
            Ok(MapAtPlan::Missing { part: -1, target }) if target == Expr::small_integer(1)
        ));
        // A borrowed view can resolve the second ordinal and the miss
        // without generating slots. Reading for the callback must still
        // account for the two canonical slots of an expandable owner.
        let MapAtPlan::Paths(visits) = s
            .map_at_positions_for_builtin(&owner, &Expr::small_integer(2))
            .unwrap()
        else {
            panic!("missing second value in {source}");
        };
        assert_eq!(visits.len(), 1);
        let read = |s: &Session| visits[0].prepare(s, owner.clone(), &Expr::symbol("f"));
        assert!(matches!(
            read(&s),
            Err(EvalError::GeneratedElementLimitExceeded { limit: 1 })
        ));
        let miss = s
            .map_at_positions_for_builtin(&owner, &Expr::small_integer(-3))
            .unwrap();
        let MapAtPlan::Missing { part: -3, target } = miss else {
            panic!("expected signed bundle miss");
        };
        shared(&target, &owner);
        s.resource_limits.generated_element_limit = 2;
        let (input, call) = read(&s).unwrap();
        shared(&input, &owner);
        assert_eq!(call.unwrap().to_string(), "f[2]");
    }

    // With a unique spine only the newly retained operator head and
    // argument consume generated slots. No guest step supplies either.
    let delayed = || {
        Expr::call(
            system_expr("Association"),
            vec![Expr::call(
                system_expr("RuleDelayed"),
                vec![Expr::symbol("x"), Expr::small_integer(1)],
            )],
        )
    };
    let MapAtPlan::Paths(paths) = s
        .map_at_positions_for_builtin(&delayed(), &Expr::small_integer(1))
        .unwrap()
    else {
        panic!("expected a delayed visit");
    };
    let install = |s: &Session| paths[0].prepare(s, delayed(), &Expr::symbol("f"));
    s.resource_limits.generated_element_limit = 1;
    assert!(matches!(
        install(&s),
        Err(EvalError::GeneratedElementLimitExceeded { limit: 1 })
    ));
    s.resource_limits.generated_element_limit = 2;
    let (updated, call) = install(&s).unwrap();
    assert!(call.is_none());
    assert_eq!(updated.to_string(), "Association[RuleDelayed[x, f[1]]]");

    // A zero step can copy a large call head out of a stored value.
    // The read must account for that atom before constructing a callback.
    let value = Expr::call(Expr::string("x".repeat(4096)), Vec::new());
    let tree = Expr::call(
        system_expr("Association"),
        vec![Expr::call(
            system_expr("Rule"),
            vec![Expr::symbol("k"), value],
        )],
    );
    let spec = s.lower_text("{1,0}").unwrap();
    let MapAtPlan::Paths(visits) = s.map_at_positions_for_builtin(&tree, &spec).unwrap() else {
        panic!("missing head visit");
    };
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let base = s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
    s.current_memory_limit = Some(base + 4095);
    assert!(matches!(
        visits[0].prepare(&s, tree.clone(), &Expr::symbol("f")),
        Err(EvalError::MemoryConstraintExceeded { limit }) if limit == base + 4095
    ));
    s.current_memory_limit = Some(base + 4096);
    let (_, call) = visits[0].prepare(&s, tree, &Expr::symbol("f")).unwrap();
    assert_eq!(args(&call.unwrap())[0], Expr::string("x".repeat(4096)));
}
