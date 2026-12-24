use super::*;

fn args(expr: &Expr) -> &SharedArgs {
    let Expr::Call { args, .. } = expr else {
        panic!("expected a call, got {expr}")
    };
    args
}

fn shared(before: &Expr, after: &Expr) {
    let (Expr::Call { head: a, args: x }, Expr::Call { head: b, args: y }) = (before, after) else {
        panic!("expected shared calls")
    };
    assert!(SharedExpr::ptr_eq(a, b));
    assert!(SharedArgs::ptr_eq(x, y));
}

#[test]
fn untouched_rules_compound_keys_and_value_siblings_share_storage() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let old = s.lower_text("<|f[k]:>{g[1],2},y:>h[3]|>").unwrap();
    let run = |s: &mut Session, rule| {
        let rule = s.lower_text(rule).unwrap();
        s.eval_replace_part(
            &system_expr("ReplacePart"),
            &SharedArgs::new(vec![old.clone(), rule]),
        )
        .unwrap()
    };
    let new = run(&mut s, "{1,2}->9");
    assert_eq!(
        new.to_string(),
        "Association[Rule[f[k], List[g[1], 9]], RuleDelayed[y, h[3]]]"
    );
    assert_eq!(
        old.to_string(),
        "Association[RuleDelayed[f[k], List[g[1], 2]], RuleDelayed[y, h[3]]]"
    );
    shared(&args(&old)[1], &args(&new)[1]);
    let before = args(&args(&old)[0]);
    let after = args(&args(&new)[0]);
    shared(&before[0], &after[0]);
    shared(&args(&before[1])[0], &args(&after[1])[0]);
    for miss in ["3->9", "System`Key[absent]->9", "1:>(9/;False)"] {
        shared(&old, &run(&mut s, miss));
    }
}

#[test]
fn budgets_cover_position_scratch_rebuilt_spines_and_rule_pairs() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    // Two owner slots, one shared Rule head, two slots per touched rule,
    // and two more slots if a List inside an entry must also be rebuilt.
    for (selector, needed) in [("1", 5), ("Span[All]", 7), ("{1,2}", 7)] {
        let source = format!("ReplacePart[<|x->{{1,2}},y:>3|>,{selector}->9]");
        let call = s.lower_text(&source).unwrap();
        let original = call.to_string();
        let run = |s: &mut Session| s.eval_replace_part(&system_expr("ReplacePart"), args(&call));
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
        let limit =
            s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
        s.current_memory_limit = Some(limit);
        s.enforce_active_memory_limit_for_projected_bytes(0)
            .unwrap();
        assert!(
            matches!(run(&mut s),Err(EvalError::MemoryConstraintExceeded{limit:n}) if n==limit)
        );
        s.current_memory_limit = Some(usize::MAX);
        s.resource_limits.generated_element_limit = needed - 1;
        assert!(
            matches!(run(&mut s),Err(EvalError::GeneratedElementLimitExceeded{limit}) if limit==needed-1)
        );
        assert_eq!(call.to_string(), original);
        s.resource_limits.generated_element_limit = needed;
        let result = run(&mut s).unwrap();
        assert_eq!(args(&result).len(), 2);
        assert_eq!(args(&args(&result)[0])[0].to_string(), "x");
    }
}

#[test]
fn a_wide_native_position_pattern_visits_each_value_once() {
    const WIDTH: usize = 4096;
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let mut items = Vec::new();
    for i in 1..=WIDTH {
        items.push(Expr::call(
            system_expr("Rule"),
            vec![Expr::small_integer(i as i64), Expr::small_integer(0)],
        ));
    }
    let tree = Expr::call(system_expr("Association"), items);
    let rule = s.lower_text("i_:>i").unwrap();
    let new = s
        .eval_replace_part(
            &system_expr("ReplacePart"),
            &SharedArgs::new(vec![tree, rule]),
        )
        .unwrap();
    assert_eq!(args(&new).len(), WIDTH);
    for item in args(&new) {
        let (key, value) = flat_association_rule_parts(item).unwrap();
        assert_eq!(key, value);
    }
}

#[test]
fn native_keyed_position_list_keeps_its_last_distinct_target() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let tree = s.lower_text("<|x->1,y->2|>").unwrap();
    let mut paths = vec![s.lower_text("{System`Key[x]}").unwrap(); 4096];
    paths.push(s.lower_text("{2}").unwrap());
    let rule = Expr::call(
        system_expr("Rule"),
        vec![
            Expr::call(system_expr("List"), paths),
            Expr::small_integer(9),
        ],
    );
    let new = s
        .eval_replace_part(
            &system_expr("ReplacePart"),
            &SharedArgs::new(vec![tree, rule]),
        )
        .unwrap();
    assert_eq!(new.to_string(), "Association[Rule[x, 9], Rule[y, 9]]");
}

#[test]
fn wide_distinct_key_check_charges_the_borrowed_index_before_copying() {
    use crate::runtime::definitions::canonical_association_rules;
    use crate::runtime::kernel_data::rebuild_budget::Budget;
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let items = (0..64)
        .map(|i| {
            Expr::call(
                system_expr("Rule"),
                vec![Expr::small_integer(i), Expr::small_integer(0)],
            )
        })
        .collect();
    let owner = SharedArgs::new(items);
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let baseline =
        s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
    let limit = baseline + owner.len() * size_of::<&Expr>() - 1;
    s.current_memory_limit = Some(limit);
    s.enforce_active_memory_limit_for_projected_bytes(0)
        .unwrap();
    assert!(
        matches!(canonical_association_rules(&mut Budget::new(&s),&owner), Err(EvalError::MemoryConstraintExceeded{limit:n}) if n==limit)
    );
    s.current_memory_limit = Some(usize::MAX);
    let checked = canonical_association_rules(&mut Budget::new(&s), &owner)
        .unwrap()
        .unwrap();
    assert!(SharedArgs::ptr_eq(&owner, &checked));
}
