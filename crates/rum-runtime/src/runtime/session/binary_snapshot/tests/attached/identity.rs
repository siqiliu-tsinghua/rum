use super::*;
use crate::runtime::{SymbolDefinition, scoping::identity::FreshClass};

fn atom(s: Symbol) -> Expr {
    Expr::Atom(Atom::Symbol(s))
}

fn local() -> Symbol {
    Symbol::with_identity(GLOBAL_CONTEXT, "same", FreshClass::Local.mint().unwrap())
}

// The two locals, the alpha and the removed generation are reachable
// exclusively via section 5. Only the old generation occurs as a key.
fn witness(reverse: bool) -> Vec<u8> {
    let mut s = Session::new();
    let mut owners = ["aAttachment", "zAttachment"];
    if reverse {
        owners.reverse();
    }
    for name in owners {
        s.definitions.insert(
            named(name),
            SymbolDefinition::with_own_value(Expr::small_integer(1)),
        );
    }
    assert!(named(owners[0]).interned_id() < named(owners[1]).interned_id());
    eval(&mut s, "retired = 1");
    eval(&mut s, "Remove[retired]");
    let old = named("retired");
    assert!(s.removed_symbols.contains(&old));
    let first = local();
    if reverse {
        let _gap = local();
    }
    let second = local();
    let alpha = Symbol::with_identity(GLOBAL_CONTEXT, "same", FreshClass::Alpha.mint().unwrap());
    s.gc_candidate_gensyms.insert(first);
    let budget = Budget::checking(Deadline::start().unwrap());
    for name in owners {
        let owner = named(name);
        let entries = [
            (old, atom(alpha), false),
            (second, atom(first), true),
            (first, atom(second), false),
        ];
        s.options.insert(
            owner,
            SymbolOptions::from_snapshot(entries.into_iter().map(Ok), &budget).unwrap(),
        );
        s.syntax_information.insert(owner, atom(alpha));
        s.message_definitions.insert(
            MessageNameKey {
                symbol: owner,
                tag: "ids".into(),
            },
            MessageDefinition {
                immediate: Some(atom(first)),
                delayed: Some(atom(second)),
            },
        );
    }
    let bytes = encode(&s).unwrap();
    let s = import(&bytes, Session::new()).unwrap();
    assert!(s.removed_symbols.contains(&old));
    assert_eq!(
        s.resolve_symbol_name("retired", true).unwrap().identity(),
        Some(1)
    );
    let a = named(owners[0]);
    let z = named(owners[1]);
    assert_eq!(s.options[&a], s.options[&z]);
    let restored = s.options[&a]
        .iter()
        .map(|(k, v, d)| (*k, as_symbol(v), d))
        .collect::<Vec<_>>();
    let (one, two) = (restored[2].0, restored[1].0);
    let other = as_symbol(&s.syntax_information[&z]);
    assert_eq!(
        restored,
        [(old, other, false), (two, one, true), (one, two, false)]
    );
    assert!(one < two);
    assert_eq!(
        s.gc_candidate_gensyms.iter().copied().collect::<Vec<_>>(),
        [one]
    );
    for (now, prior, class) in [
        (one, first, FreshClass::Local),
        (two, second, FreshClass::Local),
        (other, alpha, FreshClass::Alpha),
    ] {
        assert_ne!(now, prior);
        assert_eq!(now.interned_id(), prior.interned_id());
        assert_eq!(
            FreshClass::from_fresh_id(now.identity().unwrap()),
            Some(class)
        );
    }
    for def in s.message_definitions.values() {
        assert_eq!(def.immediate, Some(atom(one)));
        assert_eq!(def.delayed, Some(atom(two)));
    }
    assert_eq!(encode(&s).unwrap(), bytes);
    bytes
}

#[test]
fn attachment_bytes_are_independent_of_interner_order_and_identity_gaps() {
    const FLAG: &str = "RUM_TEST_V1_ATTACHED_ORDER";
    if let Ok(order) = std::env::var(FLAG) {
        let bytes = witness(order == "reverse");
        println!("ATTACHED_BYTES={bytes:02x?}");
        return;
    }
    let run = |order| {
        isolated(
            "attached::identity::attachment_bytes_are_independent_of_interner_order_and_identity_gaps",
            FLAG,
            order,
        )
        .split_once("ATTACHED_BYTES=")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .to_owned()
    };
    assert_eq!(run("forward"), run("reverse"));
}

#[test]
fn even_invalid_attachments_never_intern_synthetic_pattern_names_on_save() {
    const FLAG: &str = "RUM_TEST_V1_ATTACHED_SAVE";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "attached::identity::even_invalid_attachments_never_intern_synthetic_pattern_names_on_save",
            FLAG,
            "1",
        );
        return;
    }
    let f = named("f");
    let mut s = Session::new();
    eval(&mut s, "f[x_] := x");
    let lhs = s.lower_text("f[x_, y_, z_, a_, b_, c_, d_, e_]").unwrap();
    s.definitions.get_mut(&f).unwrap().down_values[0].lhs = lhs;
    let entry = (named("duplicate"), Expr::small_integer(5), false);
    let options = SymbolOptions::from_snapshot(
        [Ok(entry.clone()), Ok(entry)].into_iter(),
        &Budget::checking(Deadline::start().unwrap()),
    )
    .unwrap();
    s.options.insert(f, options);
    let before = named("beforeSaveCheck").interned_id();
    assert_eq!(encode(&s), Err("duplicate option name"));
    assert_eq!(named("afterInvalidSave").interned_id(), before + 1);
    s.options.remove(&f);
    s.attributes
        .insert(f, AttributeSet::from_attribute(Attribute::Protected));
    let bytes = encode(&s).unwrap();
    assert_eq!(named("afterValidSave").interned_id(), before + 2);
    assert_eq!(Symbol::new("Pattern`", "p8").interned_id(), before + 3);
    assert_eq!(
        encode(&import(&bytes, Session::new()).unwrap()).unwrap(),
        bytes
    );
}

#[test]
fn attached_protection_does_not_hide_invalid_rule_state_on_save() {
    let mut s = session();
    eval(&mut s, "f[a_] := a; f[3] = 4; SetAttributes[f, Protected]");
    let f = named("f");
    let bytes = encode(&s).unwrap();
    for phase in [Phase::Dispatch, Phase::Identity] {
        assert_eq!(
            encode_until(&s, Deadline::expire_after(phase, 0)),
            Err(budget::TIMEOUT)
        );
    }
    let original = s.definitions[&f].down_values.clone();
    let bad = |s: &mut Session, lhs, error| {
        s.definitions.get_mut(&f).unwrap().down_values[0].lhs = lhs;
        assert_eq!(encode(s), Err(error));
    };
    let wrong = s.lower_text("g[3]").unwrap();
    let alpha = s.lower_text("f[z_]").unwrap();
    bad(
        &mut s,
        wrong,
        "frozen lhs does not match definition owner or kind",
    );
    bad(&mut s, alpha, "duplicate rule identity");
    let rows = &mut s.definitions.get_mut(&f).unwrap().down_values;
    rows.clone_from(&original);
    rows.swap(0, 1);
    assert_eq!(encode(&s), Err("invalid definition dispatch order"));
    s.definitions.get_mut(&f).unwrap().down_values = original;
    assert_eq!(encode(&s).unwrap(), bytes);
}
