//! Differential controls within rum. Save frozen expressions without
//! preparing them. Independently derive each field with the normal store's
//! helpers and compare after import, including optional dispatch metadata.

use super::*;
use crate::runtime::{
    Attribute, AttributeSet, expr_contains_pattern_syntax, rule_rhs_may_splice_without_bindings,
    strip_hold_pattern, test_builtins::session_with_test_control_builtins as session,
};

fn check(lhs: Expr, rhs: Expr, guards: Vec<Expr>, mut stage: Session) {
    let mut source = session();
    eval(&mut source, "f[x_] := x");
    let f = named("f");
    let entry = &mut source.definitions.get_mut(&f).unwrap().down_values[0];
    entry.lhs = lhs;
    entry.rhs = rhs;
    entry.guards = guards.into_boxed_slice();
    let expected = stage.compile_down_value_matcher(&entry.lhs, &entry.guards);
    let ground =
        entry.guards.is_empty() && !expr_contains_pattern_syntax(strip_hold_pattern(&entry.lhs));
    let splice = rule_rhs_may_splice_without_bindings(&entry.rhs);
    let bytes = encode(&source).unwrap();
    stage.resource_limits.eval_memory_limit = Some(128 * 1024 * 1024);
    stage.begin_top_level_interrupt_budget();
    let restored = import(&bytes, stage).unwrap();
    let def = &restored.definitions[&f];
    let rule = &def.down_values[0];
    assert_eq!(rule.matcher, expected, "{}", rule.lhs);
    assert_eq!(rule.lhs_is_ground, ground, "{}", rule.lhs);
    assert_eq!(rule.rhs_may_splice_without_bindings, splice, "{}", rule.rhs);
    assert_eq!(rule.matcher_attribute_revision, restored.attribute_revision);
    let mut regular = def.clone();
    regular.note_down_values_rebuilt(&f);
    regular.note_up_values_rebuilt();
    regular.note_sub_values_rebuilt();
    assert_eq!(def, &regular, "{}", rule.lhs);
    assert_eq!(encode(&restored).unwrap(), bytes);
    assert_eq!(
        restored.checkpoint_memory_proxy_bytes(),
        Some(restored.current_memory_proxy_bytes_for_test())
    );
}

#[test]
fn frozen_patterns_rebuild_the_same_matchers_and_signatures_as_ordinary_rules() {
    let source = session();
    let lower = |s| source.lower_text(s).unwrap();
    let cases = [
        "f[1, 2, x, \"s\", g[3]]",
        "f[x_, y_Integer, z_String, System`Verbatim[g[x_]]]",
        "f[System`Except[1], System`Except[2, x_], System`Alternatives[a,b,3]]",
        "f[x_?ready, System`Condition[y_, ready[y]]]",
        "f[System`Optional[x_], System`Optional[y_, 8], System`Optional[System`Optional[z_]]]",
        "f[System`PatternSequence[System`Optional[x_], g[System`Optional[t_]], System`Optional[z_]], System`Optional[a_]]",
        "f[System`OrderlessPatternSequence[a__, b___], System`Optional[y_]]",
        "f[System`Shortest[System`Longest[System`PatternTest[System`Condition[x__Integer, ok], test]]]]",
        "f[System`Longest[System`Repeated[g[x_], {2, System`Infinity}]], System`RepeatedNull[x_, {3}]]",
        "f[System`OptionsPattern[], System`Pattern[opts, System`OptionsPattern[f]]]",
        "f[System`Pattern[opts, System`Optional[System`OptionsPattern[]]], System`Optional[System`OptionsPattern[], a, b]]",
        "f[System`Pattern[x, System`Pattern[y, System`BlankSequence[]]], System`Repeated[x, 1, 2]]",
        "f[System`KeyValuePattern[System`Rule[a, x_]]]",
        "f[System`KeyValuePattern[{System`Rule[a, x_], System`RuleDelayed[b, y_]}]]",
        "f[System`KeyValuePattern[{a, b}], System`Repeated[a, {2, 1}], System`Pattern[1, a]]",
        "f[System`Plus[c, a, System`Plus[b, y]], System`Times[8, 2]]",
        "f[System`Function[{x}, x, {System`Orderless}][b, a]]",
        "f[System`Function[g[1], System`Orderless][a, 2, 1]]",
        "System`HoldPattern[f[x___]]",
        "System`Condition[System`HoldPattern[f[3]], test[2]]",
    ];
    for (i, text) in cases.iter().enumerate() {
        let rhs = if i % 2 == 0 {
            lower("h[System`Sequence[1,2], f]")
        } else {
            lower("System`Sequence[1,2]")
        };
        let guards = if i % 3 == 1 {
            vec![lower("ok[x]"), lower("2")]
        } else {
            Vec::new()
        };
        check(lower(text), rhs, guards, session());
    }
}

#[test]
fn target_attributes_normalize_matchers_without_mutating_the_frozen_tree() {
    let mut stage = session();
    let mut attrs = AttributeSet::empty();
    attrs.insert(Attribute::Flat);
    attrs.insert(Attribute::Orderless);
    stage.set_attribute_set_for_symbol(named("wide"), attrs);
    let head = Expr::Atom(Atom::Symbol(named("wide")));
    let mut items: Vec<_> = (1..=150).rev().map(Expr::small_integer).collect();
    items.push(Expr::call(
        head.clone(),
        vec![Expr::small_integer(12), Expr::small_integer(0)],
    ));
    let lhs = Expr::call(
        Expr::Atom(Atom::Symbol(named("f"))),
        vec![Expr::call(head, items)],
    );
    check(lhs, Expr::small_integer(9), vec![], stage);
}

#[test]
fn borrowed_tag_checks_cover_held_and_nested_upset_positions() {
    let mut source = session();
    eval(&mut source, "tag /: g[tag] := hit");
    let name = named("tag");
    for lhs in [
        "System`HoldPattern[g[tag]]",
        "System`Condition[g[tag[1]], a]",
        "g[System`Pattern[x, System`Optional[tag[3], 1]]]",
        "g[System`Condition[tag, p]]",
        "tag[tag]",
    ] {
        let value = source.lower_text(lhs).unwrap();
        source.definitions.get_mut(&name).unwrap().up_values[0].lhs = value;
        let bytes = encode(&source).unwrap();
        let s = import(&bytes, session()).unwrap();
        assert_eq!(encode(&s).unwrap(), bytes);
        assert!(s.has_up_value_definitions);
    }
}

#[test]
fn orderless_rebuild_polls_inside_a_single_large_comparison() {
    let source = session();
    let prefix = "a,".repeat(1024);
    let lhs = source
        .lower_text(&format!("f[System`Plus[g[{prefix}z],g[{prefix}y]]]"))
        .unwrap();
    let mut s = session();
    eval(&mut s, "f[x_] := x");
    s.definitions.get_mut(&named("f")).unwrap().down_values[0].lhs = lhs;
    let bytes = encode(&s).unwrap();
    assert_eq!(encode(&import(&bytes, session()).unwrap()).unwrap(), bytes);
    let clock = Deadline::expire_after(Phase::Compare, 512);
    assert_eq!(
        import_until(&bytes, session(), clock).err(),
        Some(budget::TIMEOUT)
    );
}

#[test]
fn orderless_nested_calls_and_negative_powers_use_canonical_order() {
    let source = session();
    for input in [
        "f[System`Plus[g[a,z],g[a],g[a,b],g[],k[a],z,3]]",
        "f[System`Plus[System`Power[z,-2], z, System`Power[z,-1], System`Power[z,3], a]]",
        "f[System`Times[System`Power[b,-1], System`Power[a,-2], System`Power[a,-3],b]]",
        "f[System`Plus[g[2][1],g[1][3],System`Times[a,b],System`Association[1],g[b],g[a]]]",
    ] {
        check(
            source.lower_text(input).unwrap(),
            Expr::small_integer(1),
            vec![],
            session(),
        );
    }
}

#[test]
fn mixed_powers_do_not_silently_reorder_a_frozen_matcher() {
    // The comparator places a^2 before b^-1, b^-1 before c, and c
    // before a^2. Frozen inputs need not have been sorted by the target.
    let power = |base: &str, n| {
        Expr::call(
            Expr::system_symbol("Power"),
            vec![Expr::symbol(base), Expr::small_integer(n)],
        )
    };
    let cycle = [power("a", 2), power("b", -1), Expr::symbol("c")];
    let lhs = |args| {
        Expr::call(
            Expr::symbol("f"),
            vec![Expr::call(Expr::system_symbol("Plus"), args)],
        )
    };
    for mut args in [cycle.to_vec(), cycle.into_iter().rev().collect()] {
        check(lhs(args.clone()), Expr::small_integer(1), vec![], session());
        args.extend((0..20).map(Expr::small_integer));
        let mut source = session();
        eval(&mut source, "f[x_] := x");
        source.definitions.get_mut(&named("f")).unwrap().down_values[0].lhs = lhs(args);
        let bytes = encode(&source).unwrap();
        assert_eq!(
            import(&bytes, session()).err(),
            Some("inconsistent canonical order")
        );
    }
}
