use super::*;

#[test]
fn clearing_private_rule_and_removing_private_data_leave_the_registration_intact() {
    let mut s = session();
    let registration = r#"DefinePackage["Mutable`", Public[{read, erase}],
        data = 17; next[x_Integer] := x + 1;
        SetAttributes[tag, ReadProtected];
        read[] := next[data]; erase[] := (ClearAll[tag, next]; Remove[data])]"#;
    eval(&mut s, registration);
    let data = private(&s, "Mutable`", "data");
    let tag = private(&s, "Mutable`", "tag");
    assert_eq!(eval(&mut s, "Mutable`read[]"), Expr::small_integer(18));
    let bytes = encode(&s).unwrap();
    eval(&mut s, "Mutable`erase[]");
    assert!(s.removed_symbols.contains(&data));
    assert!(s.symbol_generations.is_empty());
    assert!(!s.definitions.contains_key(&private(&s, "Mutable`", "next")));
    assert!(!s.attributes.contains_key(&tag));
    assert_eq!(encode(&s).unwrap(), bytes);
    let mut restored = import(&bytes, session()).unwrap();
    assert!(restored.removed_symbols.is_empty());
    assert!(restored.symbol_generations.is_empty());
    assert_eq!(
        eval(&mut restored, "Mutable`read[]"),
        Expr::small_integer(18)
    );
    let new_tag = private(&restored, "Mutable`", "tag");
    assert_ne!(new_tag, tag);
    assert!(restored.attributes[&new_tag].contains(Attribute::ReadProtected));
}

#[test]
fn private_default_mutations_are_omitted_but_user_defaults_survive() {
    let mut s = session();
    let registration = r#"DefinePackage["Def`", Public[{set, read}], SetAttributes[state, ReadProtected]; set[x_] := (Default[state] = x); read[] := Default[state]]"#;
    eval(&mut s, registration);
    eval(&mut s, "Default[ordinary] = 7");
    let before = encode(&s).unwrap();
    eval(&mut s, "Def`set[42]");
    assert_eq!(eval(&mut s, "Def`read[]"), Expr::small_integer(42));
    let after = encode(&s).unwrap();
    assert_eq!(before, after);
    let mut restored = import(&after, session()).unwrap();
    assert_eq!(
        eval(&mut restored, "Default[ordinary]"),
        Expr::small_integer(7)
    );
    let state = private(&restored, "Def`", "state");
    assert_eq!(
        eval(&mut restored, "Def`read[]"),
        Expr::call(
            system_expr("Default"),
            vec![Expr::Atom(Atom::Symbol(state))]
        )
    );
    let default = Symbol::new(SYSTEM_CONTEXT, "Default");
    let old = private(&s, "Def`", "state");
    let stale = s.definitions[&default]
        .down_values
        .iter()
        .find(|row| {
            crate::runtime::scoping::packages::sealed_symbols_in_expr(&row.lhs).contains(&old)
        })
        .unwrap()
        .clone();
    // Replacement normally clears the old slot's defaults. A stale
    // supplied row must still fail before the encoder can drop it.
    eval(&mut s, registration);
    assert_eq!(encode(&s).unwrap(), before);
    s.definitions
        .get_mut(&default)
        .unwrap()
        .down_values
        .push(stale);
    assert_eq!(encode(&s), Err("orphaned sealed owner"));
}

#[test]
fn nested_literals_attributes_and_external_decoy_have_distinct_defaults() {
    let mut s = session();
    let registration = r#"DefinePackage["Decoy`", Public[{show}],
        state = {True, {"x", False, 3}, Null};
        SetAttributes[{{state}, tag}, {Protected, "ReadProtected"}];
        pair[] := {state, Decoy`Private`state}; show[] := pair[]]"#;
    assert_eq!(eval(&mut s, registration), Expr::string("Decoy`"));
    eval(&mut s, "Decoy`Private`state = 9");
    let expected = eval(&mut s, r#"{{True, {"x", False, 3}, Null}, 9}"#);
    assert_eq!(eval(&mut s, "Decoy`show[]"), expected);
    let bytes = encode(&s).unwrap();
    let mut restored = import(&bytes, session()).unwrap();
    for name in ["state", "tag"] {
        let attrs = s.attributes[&private(&s, "Decoy`", name)];
        assert!(attrs.contains(Attribute::Protected));
        assert!(attrs.contains(Attribute::ReadProtected));
        assert_eq!(
            restored.attributes[&private(&restored, "Decoy`", name)],
            attrs
        );
    }
    assert_eq!(eval(&mut restored, "Decoy`show[]"), expected);
    assert_eq!(encode(&restored).unwrap(), bytes);
}

#[test]
fn private_delayed_own_subvalues_and_both_kinds_of_conditions_are_inert() {
    let mut s = session();
    eval(&mut s, "x = 5");
    let registration = r#"DefinePackage["Rules`", Public[{run}],
        ok[x_] := True; seed := 7 /; ok[1] /; ok[2];
        (HoldPattern[h[x_][y_]] /; ok[x]) := x + y + seed /; ok[y];
        run[] := h[2][3]]"#;
    assert_eq!(eval(&mut s, registration), Expr::string("Rules`"));
    assert_eq!(eval(&mut s, "Rules`run[]"), Expr::small_integer(12));
    let bytes = encode(&s).unwrap();
    let mut restored = import(&bytes, session()).unwrap();
    for session in [&s, &restored] {
        let ok = private(session, "Rules`", "ok");
        let seed = &session.definitions[&private(session, "Rules`", "seed")];
        assert!(seed.delayed_own_value.is_some());
        assert_eq!(seed.own_value_guards().len(), 2);
        for guard in seed.own_value_guards() {
            assert_eq!(head(guard), ok);
        }
        let sub = &session.definitions[&private(session, "Rules`", "h")].sub_values;
        assert_eq!(sub.len(), 1);
        assert_eq!(sub[0].guards.len(), 1);
        assert_eq!(head(&sub[0].guards[0]), ok);
        assert!(
            crate::runtime::scoping::packages::sealed_symbols_in_expr(&sub[0].lhs).contains(&ok)
        );
    }
    assert_eq!(eval(&mut restored, "Rules`run[]"), Expr::small_integer(12));
    assert_eq!(encode(&restored).unwrap(), bytes);
}

#[test]
fn imported_units_remain_registrations_for_replacement_and_source_rendering() {
    let mut s = session();
    eval(&mut s, STATE);
    eval(
        &mut s,
        r#"DefinePackage["Scope`", PackageScope[{z,a}], z = 2; a = 0]"#,
    );
    eval(&mut s, "Scope`PackageScope`a = 17");
    let mut restored = import(&encode(&s).unwrap(), session()).unwrap();
    assert_eq!(
        eval(&mut restored, "Scope`PackageScope`a"),
        Expr::small_integer(17)
    );
    assert_eq!(
        restored.sealed_units[0].package_scope,
        s.sealed_units[1].package_scope
    );
    assert!(restored.sealed_units[0].private_index.is_empty());
    let old = private(&restored, "StatePkg`", "state");
    eval(&mut restored, "StatePkg`set[11]");
    let source = restored.snapshot_definitions_source().unwrap();
    let mut replay = session();
    let result = replay.eval_snapshot_restore_request(&source).unwrap();
    assert!(result.messages.is_empty(), "{:?}", result.messages);
    assert_eq!(eval(&mut replay, "StatePkg`get[]"), Expr::small_integer(0));
    eval(&mut restored, STATE);
    assert_eq!(restored.sealed_units.len(), 2);
    assert_eq!(restored.sealed_units[1].epoch, 3);
    assert!(!restored.definitions.contains_key(&old));
    assert_ne!(private(&restored, "StatePkg`", "state"), old);
    assert_eq!(
        eval(&mut restored, "StatePkg`get[]"),
        Expr::small_integer(0)
    );
    assert!(encode(&restored).is_ok());
}

#[test]
fn source_names_can_repeat_across_units_without_aliasing_or_reordering_rules() {
    let mut s = session();
    eval(&mut s, r#"Begin["Outer`Source`"]"#);
    for (ctx, n) in [("Two`", 20), ("One`", 10)] {
        let registration = format!(
            r#"DefinePackage["{ctx}", Public[{{choose}}], PackageScope[{{read}}],
                state = {n}; read[] := state;
                h[_, _] := 0; h[1, x_] := read[] + 1; h[y_, 1] := read[] + 2;
                choose[a_, b_] := h[a, b]]"#
        );
        assert_eq!(eval(&mut s, &registration), Expr::string(ctx));
    }
    eval(&mut s, "End[]");
    eval(&mut s, "Outer`Source`state = 1000");
    let calls = "{One`choose[1, 1], Two`choose[1, 1], One`choose[2, 1], Two`choose[2, 2]}";
    let expected = eval(&mut s, "{11, 21, 12, 0}");
    assert_eq!(eval(&mut s, calls), expected);
    let bytes = encode(&s).unwrap();
    let mut restored = import(&bytes, session()).unwrap();
    assert_eq!(eval(&mut restored, calls), expected);
    for ctx in ["One`", "Two`"] {
        let read = Symbol::new(format!("{ctx}PackageScope`"), "read");
        let row = &restored.definitions[&read].down_values[0];
        assert_eq!(as_symbol(&row.rhs), private(&restored, ctx, "state"));
        assert_ne!(as_symbol(&row.rhs), private(&s, ctx, "state"));
    }
    assert_eq!(encode(&restored).unwrap(), bytes);
}
