use super::*;
use crate::runtime::TrustedSystemDownValueLhs;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;

#[test]
fn all_dispatch_lanes_keep_delay_guard_order_and_matcher_revision() {
    let mut source = session();
    for statement in [
        "immediate = 5",
        "delayed := immediate /; live",
        "f[x_] := first[x] /; MatchQ[x, 1] /; live",
        "f[x_] := last[x]",
        "f[2] = 12",
        "tag /: g[tag, x_] := hit[x] /; MatchQ[x, 1]",
        "sub[3][x_] := hit[x] /; MatchQ[x, 1]",
        "live = True",
    ] {
        eval(&mut source, statement);
    }
    let bytes = encode(&source).unwrap();
    let mut stage = session();
    let old_epoch = stage.evaluation_epoch;
    let old_revision = stage.attribute_revision;
    stage.resource_limits.eval_memory_limit = Some(100_000_000);
    stage.begin_top_level_interrupt_budget();
    let before = stage.checkpoint_memory_proxy_bytes().unwrap();
    let mut s = import(&bytes, stage).unwrap();
    let maintained = s.checkpoint_memory_proxy_bytes().unwrap();
    assert!(maintained > before);
    assert_eq!(maintained, s.current_memory_proxy_bytes_for_test());
    assert!(s.evaluation_epoch > old_epoch);
    assert!(s.attribute_revision > old_revision);
    assert!(s.has_up_value_definitions);
    assert_eq!(encode(&s).unwrap(), bytes);

    let own = &s.definitions[&named("delayed")];
    assert!(own.delayed_own_value.is_some());
    assert_eq!(own.own_value_guards().len(), 1);
    let down = &s.definitions[&named("f")].down_values;
    assert_eq!(down.len(), 3);
    assert!(!down[0].delayed && down[0].lhs_is_ground);
    assert!(down[1].delayed && !down[1].lhs_is_ground);
    assert_eq!(down[1].guards.len(), 2);
    assert_eq!(
        down[1].guards,
        source.definitions[&named("f")].down_values[1].guards
    );
    assert!(down[2].guards.is_empty());
    let up = &s.definitions[&named("tag")].up_values[0];
    let sub = &s.definitions[&named("sub")].sub_values[0];
    assert_eq!(up.matcher_attribute_revision, s.attribute_revision);
    assert_eq!(sub.matcher_attribute_revision, s.attribute_revision);
    assert!(
        down.iter()
            .all(|d| d.matcher_attribute_revision == s.attribute_revision)
    );

    let calls =
        "{immediate, delayed, f[1], f[2], f[3], g[tag, 1], g[tag, 4], sub[3][1], sub[3][4]}";
    assert_eq!(
        eval(&mut s, calls).to_string(),
        "List[5, 5, first[1], 12, last[3], hit[1], g[tag, 4], hit[1], sub[3][4]]"
    );
    eval(&mut s, "live = False");
    eval(&mut s, "SetAttributes[unrelated, Listable]");
    assert_eq!(
        eval(&mut s, "{delayed, f[1], g[tag, 1], sub[3][1]}").to_string(),
        "List[delayed, last[1], hit[1], hit[1]]"
    );
}

#[test]
fn import_does_not_replay_rhs_or_prepare_a_frozen_lhs() {
    let mut source = session();
    for statement in [
        "z = hook[]",
        "hook[] := (didRun = 1; 99)",
        "rec[p] = 41",
        "p = 8",
    ] {
        eval(&mut source, statement);
    }
    let frozen = source.definitions[&named("rec")].down_values[0].lhs.clone();
    assert_eq!(frozen.to_string(), "rec[p]");
    let bytes = encode(&source).unwrap();
    let mut stage = session();
    let normal = stage.resource_limits.recursion_limit;
    stage.resource_limits.recursion_limit = 0;
    stage.tracing_enabled = true;
    let mut s = import(&bytes, stage).unwrap();
    assert!(s.trace_events.is_empty());
    assert_eq!(own(&s, "z").to_string(), "hook[]");
    assert_eq!(s.definitions[&named("rec")].down_values[0].lhs, frozen);
    assert!(!s.definitions.contains_key(&named("didRun")));
    assert_eq!(
        s.eval_text("1 + 2").unwrap().termination,
        Some(crate::runtime::EvalTerminationReason::RecursionLimit)
    );
    s.resource_limits.recursion_limit = normal;
    assert_eq!(eval(&mut s, "rec[8]").to_string(), "rec[8]");
    eval(&mut s, "Clear[p]");
    assert_eq!(eval(&mut s, "rec[p]"), Expr::small_integer(41));
    assert_eq!(eval(&mut s, "z"), Expr::small_integer(99));
    assert_eq!(own(&s, "didRun"), Expr::small_integer(1));
}

#[test]
fn rebuilt_wide_tables_dispatch_and_replace_without_stale_indexes() {
    let mut source = session();
    eval(&mut source, "wide[x_] := fallback[x]");
    for i in (0..48).rev() {
        eval(&mut source, &format!("wide[{i}] = {i}"));
        eval(&mut source, &format!("t /: g[t, {i}] = {i}"));
        eval(&mut source, &format!("nested[0][{i}] = {i}"));
    }
    let bytes = encode(&source).unwrap();
    let mut s = import(&bytes, session()).unwrap();
    assert_eq!(encode(&s).unwrap(), bytes);
    for i in 0..48 {
        for form in [
            format!("wide[{i}]"),
            format!("g[t, {i}]"),
            format!("nested[0][{i}]"),
        ] {
            assert_eq!(eval(&mut s, &form), Expr::small_integer(i));
        }
    }
    assert_eq!(eval(&mut s, "wide[99]").to_string(), "fallback[99]");
    for statement in ["wide[7] = 50", "t /: g[t, 7] = 51", "nested[0][7] = 52"] {
        eval(&mut s, statement);
    }
    assert_eq!(
        eval(&mut s, "{wide[7], g[t, 7], nested[0][7]}").to_string(),
        "List[50, 51, 52]"
    );
    assert_eq!(s.definitions[&named("wide")].down_values.len(), 49);
    assert_eq!(s.definitions[&named("t")].up_values.len(), 48);
    assert_eq!(s.definitions[&named("nested")].sub_values.len(), 48);
    let reloaded = import(&encode(&s).unwrap(), session()).unwrap();
    assert_eq!(reloaded.definitions[&named("wide")].down_values.len(), 49);
}

fn installed(plus: i64) -> Session {
    let mut stage = session();
    stage.install_system_own_value("PrivateConstant", Expr::small_integer(plus));
    stage.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_plus(),
        Expr::small_integer(plus),
    );
    stage.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_times(),
        Expr::small_integer(1),
    );
    stage
}

#[test]
fn user_defaults_merge_after_the_targets_own_installation() {
    let mut source = installed(0);
    assert_eq!(encode(&source).unwrap(), encode(&session()).unwrap());
    eval(&mut source, "Default[f] = 8");
    eval(&mut source, "Default[f, 1] := 9 /; live");
    eval(&mut source, "f[x_.] := x");
    eval(&mut source, "live = True");
    // Direct lookup tries the general rule first. An omitted argument
    // tries its position first and falls back when the guard declines.
    assert_eq!(eval(&mut source, "Default[f, 1]"), Expr::small_integer(8));
    assert_eq!(eval(&mut source, "f[]"), Expr::small_integer(9));
    let bytes = encode(&source).unwrap();
    let mut s = import(&bytes, installed(27)).unwrap();
    assert_eq!(encode(&s).unwrap(), bytes);
    let defaults = &s.definitions[&Symbol::system("Default")].down_values;
    assert_eq!(defaults.len(), 4);
    assert_eq!(defaults[0].rhs, Expr::small_integer(27));
    assert_eq!(defaults[1].rhs, Expr::small_integer(1));
    assert_eq!(defaults[2].rhs, Expr::small_integer(8));
    assert_eq!(defaults[3].rhs, Expr::small_integer(9));
    assert_eq!(defaults[3].guards.len(), 1);
    assert_eq!(
        s.definition_own_value(&Symbol::system("PrivateConstant")),
        Some(Expr::small_integer(27))
    );
    assert_eq!(eval(&mut s, "Default[f]"), Expr::small_integer(8));
    assert_eq!(eval(&mut s, "Default[f, 1]"), Expr::small_integer(8));
    assert_eq!(eval(&mut s, "f[]"), Expr::small_integer(9));
    eval(&mut s, "live = False");
    assert_eq!(eval(&mut s, "f[]"), Expr::small_integer(8));
    assert_eq!(eval(&mut s, "Default[Plus]"), Expr::small_integer(27));
    eval(&mut source, "Default[Plus] = 3");
    assert!(encode(&source).is_err());
}
