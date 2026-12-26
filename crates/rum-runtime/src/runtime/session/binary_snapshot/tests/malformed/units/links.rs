use super::*;

#[test]
fn unit_headers_counts_contexts_and_slot_links_are_checked() {
    let mut f = Frame::with(zero());
    for (record, error) in [
        (
            unit("Pkg", &[2], &[], &[("hidden", 3)], wrapper(zero())),
            "invalid, unsorted or duplicate unit context",
        ),
        (
            unit("System`", &[2], &[], &[("hidden", 3)], wrapper(zero())),
            "invalid, unsorted or duplicate unit context",
        ),
        (
            unit("λ`", &[2], &[], &[("hidden", 3)], wrapper(zero())),
            "invalid, unsorted or duplicate unit context",
        ),
        (
            unit("Pkg`", &[2, 2], &[], &[("hidden", 3)], wrapper(zero())),
            "duplicate unit link",
        ),
        (
            unit("Pkg`", &[3], &[], &[("hidden", 3)], wrapper(zero())),
            "wrong unit link context",
        ),
        (
            unit("Pkg`", &[2], &[2], &[("hidden", 3)], wrapper(zero())),
            "wrong unit link context",
        ),
        (
            unit("Pkg`", &[2], &[], &[("other", 3)], wrapper(zero())),
            "invalid private slot",
        ),
        (
            unit("Pkg`", &[2], &[], &[("hidden", 2)], wrapper(zero())),
            "wrong unit link context",
        ),
        (
            unit("Pkg`", &[2], &[], &[("hidden", 99)], wrapper(zero())),
            "invalid symbol link",
        ),
        (
            unit(
                "Pkg`",
                &[2],
                &[],
                &[("hidden", 3), ("hidden", 3)],
                wrapper(zero()),
            ),
            "invalid private slot",
        ),
        (
            [text(b"Pkg`"), u32le(u32::MAX as usize)].concat(),
            "too many unit links",
        ),
        (
            [record(wrapper(zero())), vec![0]].concat(),
            "trailing bytes",
        ),
    ] {
        f.units[0] = record;
        reject(&f.bytes(), error);
    }
    f.units[0] = record(wrapper(zero()));
    for end in 1..f.units[0].len() {
        let mut cut = Frame::with(zero());
        cut.units[0].truncate(end);
        assert!(
            import(&cut.bytes(), Session::new()).is_err(),
            "unit prefix {end}"
        );
    }
    f.names[2] = named_in("Pkg`", "exposed");
    f.names[2][text(b"Pkg`").len() + text(b"exposed").len() + 1] = 1;
    reject(&f.bytes(), "non-plain unit export");
    let mut f = Frame::with(zero());
    f.names[3] = named_in("Pkg`Private`", "hidden");
    reject(&f.bytes(), "invalid private slot");
    f.names[3] = slot("Pkg`Private`", "hidden", 1);
    reject(&f.bytes(), "non-contiguous fresh ranks");
    f.names[3] = slot("Pkg`Private`", "hidden", usize::from(u16::MAX));
    reject(&f.bytes(), "invalid or duplicate fresh rank");
}

#[test]
fn private_tier_is_not_a_back_door_into_namespace_or_persisted_state() {
    for tag in 0..=4 {
        let mut f = Frame::with(zero());
        f.namespace.insert(0, link(tag, 3));
        reject(&f.bytes(), "sealed namespace override");
    }
    let mut f = Frame::with(zero());
    f.rows.push(own_row(3, zero()));
    reject(&f.bytes(), "private state in definition section");
    f.rows[0] = own_row(2, symbol(3));
    f.units[0] = unit("Pkg`", &[2], &[], &[], wrapper(zero()));
    reject(&f.bytes(), "orphaned sealed symbol");
    f.units.clear();
    reject(&f.bytes(), "unsupported sealed identity");
    let mut f = Frame::with(symbol(3));
    reject(&f.bytes(), "sealed link in unrewritten wrapper");
    f.units[0] = record(call(
        4,
        &[string("Pkg`"), public(), call(7, &[symbol(0), zero()])],
    ));
    f.rows.push(own_row(0, symbol(1)));
    reject(&f.bytes(), "unbound private slot");
}

#[test]
fn default_rows_cannot_claim_private_slots_as_logical_owners() {
    let mut f = Frame::with(zero());
    // Insert Default just before the four wrapper heads.
    f.names.insert(4, system("Default"));
    f.units[0] = record(call(
        5,
        &[
            string("Pkg`"),
            call(7, &[call(6, &[symbol(0)])]),
            call(8, &[symbol(1), zero()]),
        ],
    ));
    let default = |owner| {
        [
            u32le(4),
            vec![2, 0],
            call(4, &[symbol(owner)]),
            zero(),
            u32le(0),
        ]
        .concat()
    };
    f.rows.push(default(2));
    roundtrip(&f.bytes());
    f.rows[0] = default(3);
    reject(&f.bytes(), "private state in definition section");
}

#[test]
fn declared_names_must_be_disjoint_even_with_different_target_contexts() {
    let mut f = Frame {
        names: vec![
            named_key("f", 0),
            named_key("g", 0),
            named_in("Pkg`", "f"),
            named_in("Pkg`PackageScope`", "g"),
            system("DefinePackage"),
            system("List"),
            system("PackageScope"),
            system("Public"),
        ],
        namespace: vec![high(0)],
        units: vec![],
        rows: vec![],
    };
    let make = |name| {
        unit(
            "Pkg`",
            &[2],
            &[3],
            &[],
            call(
                4,
                &[
                    string("Pkg`"),
                    call(6, &[call(5, &[symbol(name)])]),
                    call(7, &[call(5, &[symbol(0)])]),
                ],
            ),
        )
    };
    f.units.push(make(1));
    roundtrip(&f.bytes());
    f.names[3] = slot("Pkg`PackageScope`", "g", 0);
    reject(&f.bytes(), "non-plain unit export");
    f.names[3] = named_in("Pkg`PackageScope`", "f");
    reject(&f.bytes(), "inconsistent tier declaration");
    f.units[0] = make(0);
    f.rows.push(own_row(1, zero()));
    reject(&f.bytes(), "overlapping package tiers");
}

pub(super) fn pair() -> Frame {
    let make = |context: &str, i| {
        unit(
            context,
            &[i],
            &[],
            &[("hidden", i + 1)],
            call(
                6,
                &[
                    string(context),
                    call(8, &[call(7, &[symbol(4)])]),
                    call(9, &[symbol(5), zero()]),
                ],
            ),
        )
    };
    Frame {
        names: vec![
            named_in("Able`", "exposed"),
            slot("Able`Private`", "hidden", 1),
            named_in("Beta`", "exposed"),
            slot("Beta`Private`", "hidden", 0),
            named_key("exposed", 0),
            named_key("hidden", 0),
            system("DefinePackage"),
            system("List"),
            system("Public"),
            system("Set"),
        ],
        namespace: vec![high(0)],
        units: vec![make("Able`", 0), make("Beta`", 2)],
        rows: vec![own_row(0, symbol(1)), own_row(2, symbol(3))],
    }
}

#[test]
fn context_order_is_independent_of_process_order_and_links_do_not_cross() {
    let mut f = pair();
    let s = roundtrip(&f.bytes());
    let a = s.sealed_units[0].private_index["hidden"];
    let b = s.sealed_units[1].private_index["hidden"];
    assert!(b.identity() < a.identity());
    assert_eq!(
        s.definition_own_value(&Symbol::new("Able`", "exposed")),
        Some(Expr::Atom(Atom::Symbol(a)))
    );
    f.units.swap(0, 1);
    reject(&f.bytes(), "invalid, unsorted or duplicate unit context");
    f.units[0] = f.units[1].clone();
    reject(&f.bytes(), "invalid, unsorted or duplicate unit context");
    let mut f = pair();
    f.names[1] = slot("Able`Private`", "hidden", 0);
    reject(&f.bytes(), "invalid or duplicate fresh rank");
    let mut f = pair();
    f.units[1] = unit("Beta`", &[2], &[], &[("hidden", 1)], zero());
    reject(&f.bytes(), "wrong unit link context");
    let mut f = pair();
    for value in [symbol(3), call(3, &[zero()]), call(0, &[call(3, &[])])] {
        f.rows[0] = own_row(0, value);
        reject(&f.bytes(), "cross-unit sealed reference");
    }
    // Also check guarded rows with a sealed symbol in a nested LHS head
    // or used only in the guard.
    for (lhs, guard) in [
        (call(0, &[call(3, &[])]), zero()),
        (call(0, &[]), call(3, &[])),
    ] {
        f.rows[0] = [u32le(0), vec![2, 1], lhs, zero(), u32le(1), guard].concat();
        reject(&f.bytes(), "cross-unit sealed reference");
    }
}

#[test]
fn sealed_ranks_are_contiguous_within_a_sorted_private_tier() {
    let mut f = Frame::with(zero());
    f.names.insert(2, named_key("inside", 0));
    f.names.insert(5, slot("Pkg`Private`", "inside", 1));
    let make = |private: &[(&str, usize)]| {
        unit(
            "Pkg`",
            &[3],
            &[],
            private,
            call(
                6,
                &[
                    string("Pkg`"),
                    call(8, &[call(7, &[symbol(0)])]),
                    call(9, &[symbol(1), zero()]),
                    call(9, &[symbol(2), zero()]),
                ],
            ),
        )
    };
    f.units[0] = make(&[("hidden", 4), ("inside", 5)]);
    roundtrip(&f.bytes());
    f.units[0] = make(&[("inside", 5), ("hidden", 4)]);
    reject(&f.bytes(), "invalid private slot");
    f.units[0] = make(&[("hidden", 4), ("inside", 5)]);
    f.names[4] = slot("Pkg`Private`", "hidden", 1);
    f.names[5] = slot("Pkg`Private`", "inside", 0);
    reject(&f.bytes(), "invalid private slot");
}
