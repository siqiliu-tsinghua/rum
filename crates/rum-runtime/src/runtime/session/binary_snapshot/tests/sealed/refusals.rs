use super::*;
use crate::runtime::{AttributeSet, SymbolDefinition, scoping::identity::FreshClass};

fn registered() -> Session {
    let mut s = session();
    eval(&mut s, VALUE);
    s
}

#[test]
fn stale_handles_fail_even_if_the_current_slot_has_the_same_spelling() {
    let mut s = registered();
    let stale = private(&s, "ValuePkg`", "tag");
    eval(&mut s, "saved = ValuePkg`mk[7]");
    eval(&mut s, VALUE);
    let current = private(&s, "ValuePkg`", "tag");
    assert_ne!(current, stale);
    // The new accepts[tag[_]] pattern and the old one have different
    // identities. Check that the stored old LHS is itself an orphan.
    let accepts = &s.definitions[&Symbol::new("ValuePkg`", "accepts")];
    assert!(accepts.down_values.iter().any(|rule| {
        crate::runtime::scoping::packages::sealed_symbols_in_expr(&rule.lhs).contains(&stale)
    }));
    assert_eq!(encode(&s), Err("orphaned sealed symbol"));
    eval(&mut s, "ClearAll[saved]");
    assert_eq!(encode(&s), Err("orphaned sealed symbol"));
    eval(&mut s, "ClearAll[ValuePkg`accepts]");
    let clean = encode(&s).unwrap();
    s.definitions.insert(
        named("leak"),
        SymbolDefinition::with_own_value(Expr::Atom(Atom::Symbol(stale))),
    );
    assert_eq!(encode(&s), Err("orphaned sealed symbol"));
    s.definitions.remove(&named("leak"));
    s.definitions.insert(stale, SymbolDefinition::default());
    assert_eq!(encode(&s), Err("orphaned sealed owner"));
    s.definitions.remove(&stale);
    s.attributes
        .insert(stale, AttributeSet::from_attribute(Attribute::Protected));
    assert_eq!(encode(&s), Err("orphaned sealed owner"));
    s.attributes.remove(&stale);
    s.gc_candidate_gensyms.insert(stale);
    assert_eq!(encode(&s).err(), Some("orphaned sealed owner"));
    s.gc_candidate_gensyms.remove(&stale);
    assert_eq!(encode(&s).unwrap(), clean);
    s.sealed_units[0].private_index.insert("tag".into(), stale);
    assert_eq!(encode(&s), Err("orphaned sealed owner"));
}

#[test]
fn malformed_provided_links_do_not_get_repaired_by_name() {
    let mut s = registered();
    let tag = private(&s, "ValuePkg`", "tag");
    let original = s.sealed_units[0].clone();
    let test = |s: &mut Session| {
        assert!(encode(s).is_err());
        s.sealed_units[0] = original.clone();
        assert!(encode(s).is_ok());
    };
    s.sealed_units[0].epoch = 0;
    test(&mut s);
    s.sealed_units[0].public.swap(0, 1);
    test(&mut s);
    s.sealed_units[0]
        .package_scope
        .push(Symbol::new("ValuePkg`PackageScope`", "mk"));
    test(&mut s);
    s.sealed_units[0].private_index.clear();
    test(&mut s);
    let decoy = Symbol::new("ValuePkg`Private`", "tag");
    for wrong in [
        decoy,
        Symbol::with_identity(
            decoy.context(),
            decoy.name(),
            FreshClass::Alpha.mint().unwrap(),
        ),
        Symbol::with_identity(
            decoy.context(),
            decoy.name(),
            FreshClass::Sealed.mint().unwrap(),
        ),
        Symbol::with_identity("Other`Private`", decoy.name(), tag.identity().unwrap()),
    ] {
        s.sealed_units[0].private_index.insert("tag".into(), wrong);
        test(&mut s);
    }
    s.sealed_units[0].public[0] = tag;
    test(&mut s);
    s.sealed_units[0].held_wrapper = Expr::string("DefinePackage[]");
    test(&mut s);
    s.sealed_units.push(original);
    assert!(encode(&s).is_err());
}

#[test]
fn cross_unit_refs_are_rejected_in_declared_rows_but_supported_in_leaks() {
    let mut s = registered();
    eval(&mut s, STATE);
    let other = private(&s, "StatePkg`", "state");
    let local = private(&s, "ValuePkg`", "tag");
    let rhs = Expr::call(
        Expr::Atom(Atom::Symbol(local)),
        vec![Expr::Atom(Atom::Symbol(other))],
    );
    s.definitions.insert(
        named("outside"),
        SymbolDefinition::with_own_value(rhs.clone()),
    );
    let restored = import(&encode(&s).unwrap(), session()).unwrap();
    let Expr::Call { head, args } = own(&restored, "outside") else {
        panic!("missing leak")
    };
    assert_eq!(as_symbol(&head), private(&restored, "ValuePkg`", "tag"));
    assert_eq!(
        as_symbol(&args[0]),
        private(&restored, "StatePkg`", "state")
    );
    let owner = Symbol::new("ValuePkg`", "mk");
    s.definitions.get_mut(&owner).unwrap().down_values[0].rhs = rhs;
    assert_eq!(encode(&s), Err("cross-unit sealed reference"));
}

#[test]
fn export_metadata_survives_including_declared_but_undefined_names() {
    for metadata in [
        "SetAttributes[P`f, Listable]",
        "SetAttributes[P`PackageScope`g, Protected]",
        "Options[P`f] = {opt -> 1}",
        "P`f::usage = \"doc\"",
        r#"SyntaxInformation[P`f] = {"ArgumentsPattern" -> {_}}"#,
    ] {
        let mut s = session();
        eval(
            &mut s,
            r#"DefinePackage["P`", Public[{f}], PackageScope[{g}], state = 3]"#,
        );
        let baseline = encode(&s).unwrap();
        eval(&mut s, metadata);
        let bytes = encode(&s).unwrap();
        assert_ne!(bytes, baseline, "{metadata}");
        let restored = import(&bytes, session()).unwrap();
        for owner in [Symbol::new("P`", "f"), Symbol::new("P`PackageScope`", "g")] {
            assert!(!restored.definitions.contains_key(&owner));
            assert_eq!(restored.attributes.get(&owner), s.attributes.get(&owner));
        }
        assert_eq!(restored.options, s.options, "{metadata}");
        assert_eq!(
            restored.syntax_information, s.syntax_information,
            "{metadata}"
        );
        assert_eq!(
            restored.message_definitions, s.message_definitions,
            "{metadata}"
        );
        assert_eq!(encode(&restored).unwrap(), bytes);
    }
}

#[test]
fn dynamic_ambiguous_or_effectful_registration_is_never_a_default() {
    for (forms, expected) in [
        ("state = seed", "dynamic package initializer"),
        ("state = {1, seed}", "dynamic package initializer"),
        ("state = (seed = 9)", "dynamic package initializer"),
        ("state = 1; Print[state]", "unsupported package form"),
        ("state = 1; state = 2", "ambiguous package assignment"),
        ("state = 1; h[state_] := state", "ambiguous package binder"),
        ("h[x_] := x; h[y_] := y", "duplicate rule identity"),
        ("h[seed] := 7", "dynamic package lhs"),
        ("h[x_] := Module[{x}, x]", "ambiguous package scope"),
        ("SetAttributes[tag, attr]", "dynamic package attributes"),
    ] {
        let mut s = session();
        eval(&mut s, "seed = 4; attr = Protected");
        let registration = format!(r#"DefinePackage["P`", Public[{{f}}], {forms}]"#);
        assert_eq!(eval(&mut s, &registration), Expr::string("P`"));
        assert_eq!(encode(&s), Err(expected), "{forms}");
    }
}

#[test]
fn definition_preparation_must_not_be_required_for_a_private_rule() {
    for forms in [
        "h[x_seed] := 1",
        "h[x_][y_] := x",
        "h[_?seed][y_] := y",
        "SetAttributes[h, Orderless]; h[2, 1] := 3",
        "SetAttributes[tag, Orderless]; h[tag[2, 1]] := 3",
        "h[_] := other; h[x_][y_] := x",
    ] {
        let mut s = session();
        eval(&mut s, "seed = Integer; x = 5");
        let registration = format!(r#"DefinePackage["P`", Public[{{f}}], {forms}]"#);
        assert_eq!(eval(&mut s, &registration), Expr::string("P`"));
        assert_eq!(encode(&s).err(), Some("dynamic package lhs"), "{forms}");
    }
}
