use super::super::attached::{attach, entry, message, option};
use super::*;
use crate::runtime::session::binary_snapshot::budget::TIMEOUT;
use crate::runtime::{Attribute, AttributeSet, scoping::identity::FreshClass};

fn references(owner: usize, i: usize) -> [Bytes; 5] {
    let value = call(i, &[zero()]);
    [
        entry(owner, 0, &[option(i, 0, zero())], None, &[]),
        entry(owner, 0, &[option(0, 1, value.clone())], None, &[]),
        entry(owner, 0, &[], Some(value.clone()), &[]),
        entry(
            owner,
            0,
            &[],
            None,
            &[message(b"now", [1, 0], std::slice::from_ref(&value))],
        ),
        entry(owner, 0, &[], None, &[message(b"lazy", [0, 1], &[value])]),
    ]
}

#[test]
fn foreign_or_missing_slots_are_checked_even_when_only_metadata_mentions_them() {
    let mut f = links::pair();
    f.rows.clear();
    for row in references(0, 1) {
        roundtrip(&attach(f.bytes(), &[row]));
    }
    for row in references(0, 3) {
        reject(&attach(f.bytes(), &[row]), "cross-unit sealed reference");
    }
    // Same spelling, different rank. Retiring one slot must not route
    // any name or value to the other unit.
    f.units[1] = unit("Beta`", &[2], &[], &[], zero());
    for row in references(0, 3) {
        reject(&attach(f.bytes(), &[row]), "orphaned sealed symbol");
    }
    let mut f = Frame::with(zero());
    reject(
        &attach(f.bytes(), &[entry(3, 1, &[], None, &[])]),
        "private metadata owner",
    );
    reject(
        &attach(f.bytes(), &[entry(0, 1, &[], None, &[])]),
        "unattached metadata owner",
    );
    f.namespace.insert(0, link(1, 2));
    reject(
        &attach(f.bytes(), &[entry(2, 1, &[], None, &[])]),
        "removed symbol has state",
    );
}

#[test]
fn section_five_rejections_consume_no_interned_pairs_or_class_intervals() {
    const FLAG: &str = "RUM_TEST_V1_ATTACHED_PRECHECK";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::units::attached::section_five_rejections_consume_no_interned_pairs_or_class_intervals",
            FLAG,
            "1",
        );
        return;
    }
    let mut f = Frame::with(zero());
    f.names
        .push([text(b"Z`"), text(b"freshLocal"), link(1, 0)].concat());
    f.names
        .push([text(b"Z`"), text(b"freshOtherAlpha"), link(3, 0)].concat());
    let make = |flags| {
        attach(
            f.bytes(),
            &[entry(
                2,
                1,
                &[option(8, 0, symbol(9))],
                None,
                &[message(b"template", flags, &[symbol(3), zero()])],
            )],
        )
    };
    let valid = make([1, 1]);
    let mut protected = Session::new();
    protected.set_attribute_set_for_symbol(
        Symbol::new("Pkg`", "exposed"),
        AttributeSet::from_attribute(Attribute::Protected),
    );
    let classes = [FreshClass::Local, FreshClass::Sealed, FreshClass::Alpha];
    let serials = classes.map(|c| c.last_serial());
    let before = named("beforeAttachedCheck").interned_id();
    assert_eq!(
        import(&valid, protected).err(),
        Some("protected metadata override")
    );
    reject(&make([1, 2]), "invalid boolean");
    reject(&make([0, 0]), "missing message template");
    reject(&make([1, 0]), "trailing bytes");
    reject(
        &attach(links::pair().bytes(), &[references(0, 3)[0].clone()]),
        "cross-unit sealed reference",
    );
    for (phase, visits) in [
        (Phase::Attached, 2),
        (Phase::Relink, 12),
        (Phase::AttachedInstall, 0),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        assert_eq!(
            import_until(&valid, Session::new(), clock).err(),
            Some(TIMEOUT),
            "{phase:?}"
        );
    }
    assert_eq!(classes.map(|c| c.last_serial()), serials);
    assert_eq!(named("afterAttachedCheck").interned_id(), before + 1);
    // Calibrate both observers on a success with all three classes.
    roundtrip(&valid);
    assert_eq!(classes.map(|c| c.last_serial()), serials.map(|n| n + 1));
    assert!(named("afterAttachedSuccess").interned_id() > before + 3);
}

#[test]
fn wrapper_rows_options_syntax_and_both_message_values_share_one_million_nodes() {
    // Twelve registration nodes, one own value, one option value,
    // a syntax call and head, and two templates leave N argument slots.
    const N: usize = 1_000_000 - 18;
    let image = |n| {
        let mut f = Frame::with(zero());
        f.rows.push(own_row(2, zero()));
        let syntax = [link(4, n), symbol(3), symbol(3).repeat(n)].concat();
        attach(
            f.bytes(),
            &[entry(
                2,
                0,
                &[option(3, 1, symbol(3))],
                Some(syntax),
                &[message(b"both", [1, 1], &[zero(), symbol(3)])],
            )],
        )
    };
    let mut s = roundtrip(&image(N));
    let Expr::Call { args, .. } = s
        .syntax_information
        .get_mut(&Symbol::new("Pkg`", "exposed"))
        .unwrap()
    else {
        panic!("expected syntax call")
    };
    assert_eq!(args.len(), N);
    args.get_mut().unwrap().push(Expr::small_integer(0));
    assert_eq!(encode(&s), Err("expression depth or node limit"));
    reject(&image(N + 1), "expression depth or node limit");
}
