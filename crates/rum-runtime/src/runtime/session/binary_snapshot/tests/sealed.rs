use super::*;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;
use crate::runtime::{Attribute, Capability, CapabilityPolicy, system_expr};

mod defaults;
mod metadata;
mod ranks;
mod refusals;

const STATE: &str = r#"DefinePackage["StatePkg`", Public[{set, get}], state = 0; set[x_] := state = x; get[] := state]"#;
const VALUE: &str = r#"DefinePackage["ValuePkg`", Public[{mk, accepts, mutate}], SetAttributes[tag, Protected]; mk[x_] := tag[x]; accepts[tag[_]] := True; accepts[_] := False; mutate[] := (mk[x_] := tag[x + 1])]"#;

fn private(s: &Session, context: &str, name: &str) -> Symbol {
    s.sealed_units
        .iter()
        .find(|u| u.package_context == context)
        .unwrap()
        .private_index[name]
}

fn head(value: &Expr) -> Symbol {
    let Expr::Call { head, .. } = value else {
        panic!("expected call {value}");
    };
    as_symbol(head)
}

#[test]
fn units_restore_private_defaults_and_current_public_rows_with_new_handles() {
    let mut source = session();
    eval(&mut source, VALUE);
    eval(&mut source, STATE);
    let old = private(&source, "ValuePkg`", "tag");
    eval(&mut source, "thm = ValuePkg`mk[7]");
    eval(&mut source, "ValuePkg`mutate[]");
    eval(&mut source, "StatePkg`Private`state = 999");
    let bytes = encode(&source).unwrap();
    assert_eq!(
        eval(&mut source, "StatePkg`set[42]; StatePkg`get[]"),
        Expr::small_integer(42)
    );
    assert_eq!(encode(&source).unwrap(), bytes);
    let mut stage = session();
    stage.resource_limits.eval_memory_limit = Some(100_000_000);
    stage.begin_top_level_interrupt_budget();
    stage.next_source_unit_epoch = 17;
    let mut s = import(&bytes, stage).unwrap();
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(s.sealed_units[0].package_context, "StatePkg`");
    assert_eq!(s.sealed_units[0].epoch, 18);
    assert_eq!(s.sealed_units[1].epoch, 19);
    assert_eq!(s.next_source_unit_epoch, 19);
    assert_eq!(encode(&s).unwrap(), bytes);
    let tag = private(&s, "ValuePkg`", "tag");
    assert_ne!(tag, old);
    assert_ne!(
        tag,
        private(&import(&bytes, session()).unwrap(), "ValuePkg`", "tag")
    );
    assert!(s.attributes[&tag].contains(Attribute::Protected));
    assert_eq!(head(&own(&s, "thm")), tag);
    assert_eq!(eval(&mut s, "ValuePkg`accepts[thm]").to_string(), "True");
    assert_eq!(
        eval(&mut s, "ValuePkg`accepts[ValuePkg`Private`tag[7]]").to_string(),
        "False"
    );
    let mutated = eval(&mut s, "ValuePkg`mk[7]");
    assert_eq!(head(&mutated), tag);
    assert_eq!(mutated.to_string(), "ValuePkg`Private`tag[8]");
    assert_eq!(eval(&mut s, "StatePkg`get[]"), Expr::small_integer(0));
    assert_eq!(
        eval(&mut s, "StatePkg`set[9]; StatePkg`get[]"),
        Expr::small_integer(9)
    );
    assert_eq!(
        eval(&mut s, "StatePkg`Private`state"),
        Expr::small_integer(999)
    );
}

#[test]
fn diagnostic_policy_remains_the_targets_and_only_exact_handles_reveal_the_unit() {
    let mut source = session();
    eval(&mut source, VALUE);
    let bytes = encode(&source).unwrap();
    for visible in [true, false] {
        let mut stage = session();
        stage.set_capability_policy(if visible {
            CapabilityPolicy::allow([Capability::Pure, Capability::Diagnostic])
        } else {
            CapabilityPolicy::allow([Capability::Pure])
        });
        let mut s = import(&bytes, stage).unwrap();
        for (symbol, expected) in [
            (private(&s, "ValuePkg`", "tag"), visible),
            (Symbol::new("ValuePkg`Private`", "tag"), false),
        ] {
            let info = s
                .evaluate(Expr::call(
                    system_expr("Information"),
                    vec![Expr::Atom(Atom::Symbol(symbol))],
                ))
                .unwrap();
            assert_eq!(
                info.to_string()
                    .contains(r#"Rule["SealedUnit", "ValuePkg`"]"#),
                expected,
                "{info}"
            );
        }
    }
}

#[test]
fn private_rules_rewrite_bound_owners_heads_patterns_and_guards_only() {
    let guarded = || {
        let mut s = session();
        crate::runtime::test_builtins::register_test_sameq_builtin(&mut s);
        s
    };
    let mut source = guarded();
    eval(
        &mut source,
        r#"DefinePackage["Chain`", Public[{answer, reveal, choose}], PackageScope[{limit}],
        limit = 3; state = 1; SetAttributes[tag, {Protected}];
        ok[x_] := If[SameQ[x, state], False, True];
        helper[_] := 0; helper[tag[x_]] := x + limit /; ok[x];
        reveal[x_] := tag[x]; answer[x_] := helper[tag[x]];
        choose[tag[x_]] := x /; ok[x]; choose[_] := 0]"#,
    );
    eval(&mut source, "Chain`PackageScope`limit = 10");
    eval(&mut source, "saved = Chain`reveal[6]");
    assert_eq!(
        eval(&mut source, "Chain`answer[3]"),
        Expr::small_integer(13)
    );
    assert_eq!(eval(&mut source, "Chain`answer[1]"), Expr::small_integer(0));
    let bytes = encode(&source).unwrap();
    let mut s = import(&bytes, guarded()).unwrap();
    let ok = private(&s, "Chain`", "ok");
    let helper = private(&s, "Chain`", "helper");
    for name in [helper, Symbol::new("Chain`", "choose")] {
        let entries = &s.definitions[&name].down_values;
        assert_eq!(entries.len(), 2);
        assert_eq!(head(&entries[0].lhs), name);
        assert_eq!(head(&entries[0].guards[0]), ok);
    }
    assert_eq!(eval(&mut s, "Chain`answer[3]"), Expr::small_integer(13));
    assert_eq!(eval(&mut s, "Chain`answer[1]"), Expr::small_integer(0));
    assert_eq!(eval(&mut s, "Chain`choose[saved]"), Expr::small_integer(6));
    assert_eq!(
        eval(&mut s, "Chain`choose[Chain`Private`tag[6]]"),
        Expr::small_integer(0)
    );
    assert_eq!(encode(&s).unwrap(), bytes);
}
