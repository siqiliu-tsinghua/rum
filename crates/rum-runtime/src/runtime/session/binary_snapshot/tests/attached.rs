mod identity;

use super::*;
use crate::runtime::{
    Attribute, AttributeSet, BuiltinMessageSpec, BuiltinSpec, MemoryGrowthContract,
    MessageDefinition, MessageNameKey, TrustedSystemDownValueLhs,
    metadata::parse_attribute_set_expr, options::SymbolOptions,
    test_builtins::session_with_test_control_builtins as session,
};

fn message(s: &mut Session, symbol: Symbol) {
    s.message_definitions.insert(
        MessageNameKey {
            symbol,
            tag: "dual λ".into(),
        },
        MessageDefinition {
            immediate: Some(Expr::string("now")),
            delayed: Some(Expr::Atom(Atom::Symbol(named("later")))),
        },
    );
}

#[test]
fn attributed_protected_rules_retain_ordered_options_syntax_defaults_and_both_templates() {
    let mut source = session();
    for form in [
        "Default[f] = 8",
        "f[x_.] := x",
        "Options[f] = {Z`opt -> 5, A`opt :> later, System`Heads -> True}",
        r#"SyntaxInformation[f] = {"ArgumentsPattern" -> {_}}"#,
        r#"f::now = "hello""#,
        r#"f::lazy := later"#,
        "SetAttributes[f, {HoldFirst, HoldRest, Protected, ReadProtected, Temporary}]",
        "later = 17",
        "Other`g = 2",
        "SetAttributes[Other`g, Listable]",
    ] {
        eval(&mut source, form);
    }
    let f = named("f");
    let g = Symbol::new("Other`", "g");
    message(&mut source, f);
    message(&mut source, g);
    source.message_symbol_counts.clear(); // derived, never a capture filter
    let bytes = encode(&source).unwrap();
    let mut stage = session();
    assert!(stage.cached_attribute_set_for_symbol(&f).is_empty());
    assert!(stage.attribute_set_cache.contains_key(&f));
    let revision = stage.attribute_revision;
    let epoch = stage.evaluation_epoch;
    stage.resource_limits.eval_memory_limit = Some(usize::MAX);
    stage.begin_top_level_interrupt_budget();
    let mut s = import(&bytes, stage).unwrap();
    assert_eq!(s.attribute_revision, revision + 1);
    assert_eq!(s.evaluation_epoch, epoch + 1);
    assert!(s.attribute_set_cache.is_empty());
    assert_eq!(s.attributes, source.attributes);
    assert_eq!(
        s.attributes[&f],
        AttributeSet::from_attribute(Attribute::HoldAll)
            .with(Attribute::Protected)
            .with(Attribute::ReadProtected)
            .with(Attribute::Temporary)
    );
    assert_eq!(s.options, source.options);
    let options = s.options[&f]
        .iter()
        .map(|(name, value, delayed)| (*name, value.to_string(), delayed))
        .collect::<Vec<_>>();
    assert_eq!(
        options,
        [
            (Symbol::new("Z`", "opt"), "5".into(), false),
            (Symbol::new("A`", "opt"), "later".into(), true),
            (Symbol::system("Heads"), "True".into(), false),
        ]
    );
    assert_eq!(s.message_definitions, source.message_definitions);
    assert_eq!(s.message_symbol_counts[&f], 3);
    assert_eq!(s.message_symbol_counts[&g], 1);
    assert_eq!(s.syntax_information, source.syntax_information);
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&s).unwrap(), bytes);
    assert_eq!(eval(&mut s, "Default[f]"), Expr::small_integer(8));
    assert!(
        s.cached_attribute_set_for_symbol(&f)
            .contains(Attribute::Protected)
    );
    let blocked = s.eval_text("f[1] = 42").unwrap();
    assert!(!blocked.messages.is_empty());
    assert_eq!(s.definitions[&f].down_values.len(), 1);
}

#[test]
fn restored_attributes_are_in_force_at_the_first_matcher_compilation() {
    let mut source = session();
    eval(&mut source, "f[x_] := x; wide[0] = 2");
    let f = named("f");
    let lhs = source.lower_text("f[wide[3, wide[2, 1]]]").unwrap();
    source.definitions.get_mut(&f).unwrap().down_values[0].lhs = lhs.clone();
    let plain = source.compile_down_value_matcher(&lhs, &[]);
    eval(&mut source, "SetAttributes[wide, {Orderless, Flat}]");
    let expected = source.compile_down_value_matcher(&lhs, &[]);
    assert_ne!(plain, expected, "control must require normalization");
    let mut stage = session();
    assert!(
        stage
            .cached_attribute_set_for_symbol(&named("wide"))
            .is_empty()
    );
    let s = import(&encode(&source).unwrap(), stage).unwrap();
    let rule = &s.definitions[&f].down_values[0];
    assert_eq!(rule.lhs, lhs);
    assert_eq!(rule.matcher, expected);
    assert_eq!(rule.matcher_attribute_revision, s.attribute_revision);
    assert!(s.attribute_set_cache.is_empty());
}

#[test]
fn values_stubs_and_default_arguments_do_not_promote_standalone_metadata() {
    let mut source = session();
    for form in [
        "keep = HoldComplete[onlyValue]",
        r#"DeclarePackage["Stub`", {"pending"}]"#,
        "Default[onlyDefault] = 8",
    ] {
        eval(&mut source, form);
    }
    let clean = encode(&source).unwrap();
    for s in [
        named("onlyValue"),
        named("onlyDefault"),
        Symbol::new("Stub`", "pending"),
    ] {
        assert!(!source.definitions.contains_key(&s));
        source
            .attributes
            .insert(s, AttributeSet::from_attribute(Attribute::Temporary));
        source.syntax_information.insert(s, Expr::string("extra"));
        message(&mut source, s);
    }
    assert_eq!(encode(&source).unwrap(), clean);
}

fn installed() -> Session {
    let mut s = session();
    s.register_builtin(
        BuiltinSpec::with_attributes(
            "SnapshotConstant",
            "catalog",
            AttributeSet::from_attribute(Attribute::Protected),
            MemoryGrowthContract::NonAmplifying,
        )
        .with_messages(&[BuiltinMessageSpec {
            tag: "usage",
            template: "catalog",
        }]),
    );
    s.install_system_own_value("SnapshotConstant", Expr::small_integer(7));
    s.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_plus(),
        Expr::small_integer(0),
    );
    s
}

#[test]
fn catalog_and_installed_metadata_stay_local_and_changed_system_rows_fail_closed() {
    let clean = encode(&Session::new()).unwrap();
    let s = installed();
    assert_eq!(encode(&s).unwrap(), clean);
    let constant = Symbol::system("SnapshotConstant");
    let restored = import(&clean, installed()).unwrap();
    assert_eq!(restored.attributes[&constant], s.attributes[&constant]);
    assert_eq!(
        restored.builtins[&constant].messages,
        s.builtins[&constant].messages
    );
    assert_eq!(
        restored.definition_own_value(&constant),
        Some(Expr::small_integer(7))
    );
    for owner in [
        constant,
        Symbol::system("Default"),
        Symbol::system("Plus"),
        Symbol::system("Other"),
    ] {
        for field in 0..4 {
            let mut s = installed();
            match field {
                0 => {
                    s.attributes
                        .insert(owner, AttributeSet::from_attribute(Attribute::Temporary));
                }
                1 => {
                    eval(&mut s, "Options[x] = {opt -> 1}");
                    let options = s.options.remove(&named("x")).unwrap();
                    s.options.insert(owner, options);
                }
                2 => {
                    s.syntax_information.insert(owner, Expr::small_integer(2));
                }
                _ => message(&mut s, owner),
            }
            assert_eq!(
                encode(&s),
                Err("modified installed metadata"),
                "{owner} {field}"
            );
        }
    }
    let mut s = installed();
    s.attributes.remove(&constant);
    assert_eq!(encode(&s), Err("modified installed metadata"));
}

#[test]
fn invalid_stored_data_is_not_repaired_or_elided_by_capture() {
    let mut s = session();
    eval(&mut s, "f = 3");
    let f = named("f");
    let attrs =
        parse_attribute_set_expr(&s.lower_text("{System`HoldFirst, System`HoldRest}").unwrap())
            .unwrap();
    s.attributes.insert(f, attrs);
    assert_eq!(encode(&s), Err("invalid attribute mask"));
    s.attributes.insert(f, AttributeSet::empty());
    assert_eq!(encode(&s), Err("empty stored attributes"));
    s.attributes.remove(&f);
    s.options.insert(f, SymbolOptions::default());
    assert_eq!(encode(&s), Err("empty stored options"));
    let entries = [true, false]
        .into_iter()
        .map(|delayed| Ok((named("same"), Expr::small_integer(1), delayed)));
    let duplicate =
        SymbolOptions::from_snapshot(entries, &Budget::checking(Deadline::start().unwrap()))
            .unwrap();
    s.options.insert(f, duplicate);
    assert_eq!(encode(&s), Err("duplicate option name"));
    s.options.remove(&f);
    s.message_definitions.insert(
        MessageNameKey {
            symbol: f,
            tag: "empty".into(),
        },
        MessageDefinition::default(),
    );
    assert_eq!(encode(&s), Err("missing message template"));
}
