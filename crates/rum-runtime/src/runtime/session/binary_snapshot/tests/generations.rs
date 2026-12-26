use super::*;
use crate::runtime::test_builtins::register_test_sameq_builtin;

fn held_pair(session: &Session, name: &str) -> Symbol {
    let Expr::Call { head, args } = own(session, name) else {
        panic!("expected HoldComplete")
    };
    assert_eq!(as_symbol(&head), Symbol::system("HoldComplete"));
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], args[1], "aliases in {name}");
    as_symbol(&args[0])
}

#[test]
fn held_generations_immediate_rhs_and_unique_survive_together() {
    fn session() -> Session {
        let mut s = crate::runtime::test_builtins::session_with_test_control_builtins();
        register_test_sameq_builtin(&mut s);
        s
    }

    let mut source = session();
    for line in [
        "x = 5",
        "old = HoldComplete[x]",
        "Remove[x]",
        "x = 6",
        "new = HoldComplete[x]",
        "z = hook[]",
        "hook[] := (didRun = 1; 99)",
        "u = Unique[]",
    ] {
        eval(&mut source, line);
    }
    let mut restored = import(&encode(&source).unwrap(), session()).unwrap();
    let observations = "{SameQ[old, new], ValueQ[didRun], SameQ[u, Unique[]]}";
    for s in [&mut source, &mut restored] {
        assert_eq!(
            eval(s, observations).to_string(),
            "List[False, False, False]"
        );
        assert_eq!(eval(s, "z"), Expr::small_integer(99));
        assert_eq!(eval(s, "ValueQ[didRun]").to_string(), "True");
        assert_eq!(eval(s, "Unique[]").to_string(), "$3");
    }
}

#[test]
fn held_before_and_after_each_remove_keeps_identity_aliases_and_the_next_generation() {
    for removals in 1..=2u64 {
        let mut source = Session::new();
        let mut history = Vec::new();
        // Lower each form only after the preceding Remove has changed resolution.
        for generation in 0..=removals {
            eval(&mut source, &format!("x = {}", 40 + generation));
            let name = format!("held{generation}");
            eval(&mut source, &format!("{name} = HoldComplete[x, x]"));
            let x = held_pair(&source, &name);
            assert_eq!(x.identity(), (generation != 0).then_some(generation));
            history.push(x);
            if generation < removals {
                eval(&mut source, "Remove[x]");
            }
        }
        eval(&mut source, "lastAlias = HoldComplete[x, x]");
        let active = *history.last().unwrap();
        let bytes = encode(&source).unwrap();
        let mut stage = Session::new();
        register_test_sameq_builtin(&mut stage);
        let mut restored = import(&bytes, stage).unwrap();
        assert_eq!(encode(&restored).unwrap(), bytes);
        for (i, &before) in history.iter().enumerate() {
            let after = held_pair(&restored, &format!("held{i}"));
            assert_eq!(after, before);
            assert_eq!(after.interned_id(), active.interned_id());
            assert!(std::ptr::eq(after.name(), active.name()));
            assert_eq!(restored.removed_symbols.contains(&after), before != active);
            if before != active {
                assert!(restored.definition_own_value(&after).is_none());
                assert_eq!(
                    eval(&mut restored, &format!("SameQ[held{i}, lastAlias]")).to_string(),
                    "False"
                );
            }
        }
        assert_eq!(held_pair(&restored, "lastAlias"), active);
        assert_eq!(restored.resolve_symbol_name("x", false), Some(active));
        assert_eq!(
            eval(&mut restored, "x"),
            Expr::integer((40 + removals).into())
        );
        eval(&mut restored, "Remove[x]");
        assert_eq!(
            restored.resolve_symbol_name("x", true).unwrap().identity(),
            Some(removals + 1)
        );
        assert!(restored.removed_symbols.contains(&active));
        assert_eq!(source.resolve_symbol_name("x", true), Some(active));
        assert!(!source.removed_symbols.contains(&active));
    }
}

#[test]
fn active_name_without_a_definition_survives_unreferenced_removal_history() {
    let mut source = Session::new();
    for _ in 0..2 {
        eval(&mut source, "Remove[x]");
    }
    let bytes = encode(&source).unwrap();
    let mut restored = import(&bytes, Session::new()).unwrap();
    let active = restored.active_symbol_for_name(GLOBAL_CONTEXT, "x");
    assert_eq!(active.identity(), Some(2));
    assert!(restored.removed_symbols.is_empty());
    assert_eq!(restored.resolve_symbol_name("x", false), None);
    eval(&mut restored, "x = 9");
    assert_eq!(
        restored.definition_own_value(&active),
        Some(Expr::small_integer(9))
    );
    eval(&mut restored, "Remove[x]");
    assert_eq!(
        restored
            .active_symbol_for_name(GLOBAL_CONTEXT, "x")
            .identity(),
        Some(3)
    );
}

#[test]
fn reachability_includes_heads_and_guards_even_without_an_own_value() {
    let mut source = Session::new();
    eval(&mut source, "f[a_] := HoldComplete[x[a]] /; ok[a]");
    eval(&mut source, "Remove[x, ok]");
    let restored = import(&encode(&source).unwrap(), Session::new()).unwrap();
    assert!(restored.removed_symbols.contains(&named("x")));
    assert!(restored.removed_symbols.contains(&named("ok")));
    let f = &restored.definitions[&named("f")].down_values[0];
    assert_eq!(f.guards.len(), 1);
    assert_eq!(f.rhs, source.definitions[&named("f")].down_values[0].rhs);
    assert_eq!(
        f.guards,
        source.definitions[&named("f")].down_values[0].guards
    );
}
