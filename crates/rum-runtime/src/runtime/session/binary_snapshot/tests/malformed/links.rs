use super::*;

fn fresh(name: &str, tag: u8, rank: usize) -> Bytes {
    [text(b"Global`"), text(name.as_bytes()), link(tag, rank)].concat()
}

fn system(name: &str) -> Bytes {
    [text(b"System`"), text(name.as_bytes()), vec![0; 9]].concat()
}

fn rule(owner: usize, kind: u8, lhs: Bytes) -> Bytes {
    [u32le(owner), vec![kind, 1], lhs, zero(), u32le(0)].concat()
}

fn app(head: usize, arg: Bytes) -> Bytes {
    [link(4, 1), link(0, head), arg].concat()
}

#[test]
fn unrelated_owner_is_rejected_before_interning_or_reserving() {
    use crate::runtime::scoping::identity::FreshClass;
    const FLAG: &str = "RUM_TEST_V1_NO_INTERN";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::links::unrelated_owner_is_rejected_before_interning_or_reserving",
            FLAG,
            "1",
        );
        return;
    }
    let stage = Session::new();
    let bytes = pack(
        &[fresh("badFreshHead", 1, 0), named_key("unrelatedOwner", 0)],
        &[high(0)],
        &[rule(1, 2, app(0, zero()))],
    );
    let serial = FreshClass::Local.last_serial();
    let before = named("beforeBadLink").interned_id();
    assert!(matches!(
        import(&bytes, stage),
        Err("frozen lhs does not match definition owner or kind")
    ));
    assert_eq!(FreshClass::Local.last_serial(), serial);
    assert_eq!(named("afterBadLink").interned_id(), before + 1);
}

#[test]
fn real_process_allocators_stop_at_the_last_payload() {
    use crate::runtime::EvalError;
    use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};
    const FLAG: &str = "RUM_TEST_V1_EXHAUST";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::links::real_process_allocators_stop_at_the_last_payload",
            FLAG,
            "1",
        );
        return;
    }
    for (class, tag) in [(FreshClass::Local, 1), (FreshClass::Alpha, 3)] {
        let bytes = pack(
            &[fresh("stem", tag, 0), fresh("stem", tag, 1)],
            &[high(0)],
            &[own_row(0, link(0, 1))],
        );
        class.reserve(MAX_SERIAL - class.last_serial() - 2).unwrap();
        let s = import(&bytes, Session::new()).unwrap();
        let first = Symbol::with_identity(GLOBAL_CONTEXT, "stem", class.tag() | (MAX_SERIAL - 1));
        let last = as_symbol(&s.definition_own_value(&first).unwrap());
        assert_eq!(last.identity(), Some(class.tag() | MAX_SERIAL));
        assert_eq!(encode(&s).unwrap(), bytes);
        reject(&bytes, "fresh identity space exhausted");
        assert_eq!(class.mint(), None);
        assert_eq!(class.last_serial(), MAX_SERIAL);
    }
    let class = FreshClass::Sealed;
    class.reserve(MAX_SERIAL - class.last_serial() - 1).unwrap();
    let mut s = Session::new();
    // A two-slot unit cannot take the sole remaining ID from the next unit.
    assert!(matches!(
        s.eval_text("DefinePackage[\"Last`\", a = 1; b = 2]"),
        Err(EvalError::VmError(message)) if message == "sealed symbol identity space exhausted"
    ));
    assert_eq!(class.last_serial(), MAX_SERIAL - 1);
    assert!(s.sealed_units.is_empty());
    eval(&mut s, "DefinePackage[\"Last`\", secret = 9]");
    let last = s.sealed_units[0].private_index["secret"];
    assert_eq!(last.identity(), Some(class.tag() | MAX_SERIAL));
    assert!(matches!(
        s.eval_text("DefinePackage[\"Last`\", secret = 13]"),
        Err(EvalError::VmError(message)) if message == "sealed symbol identity space exhausted"
    ));
    assert_eq!(s.sealed_units[0].private_index["secret"], last);
    assert_eq!(s.definition_own_value(&last), Some(Expr::small_integer(9)));
    assert_eq!(class.mint(), None);
}

#[test]
fn maximum_depth_rules_rebuild_matchers_and_reject_one_extra_layer() {
    let mut lhs = zero();
    for _ in 1..128 {
        lhs = app(0, lhs);
    }
    let make = |lhs| pack(&[named_key("f", 0)], &[high(0)], &[rule(0, 2, lhs)]);
    let bytes = make(lhs.clone());
    let s = import(&bytes, Session::new()).unwrap();
    assert_eq!(encode(&s).unwrap(), bytes);
    reject(&make(app(0, lhs)), "expression depth or node limit");
}

#[test]
fn symbol_order_spelling_unreachable_keys_and_class_ranks() {
    let a = named_key("a", 0);
    let b = named_key("b", 0);
    for (keys, expected) in [
        (
            vec![b.clone(), a.clone()],
            "unsorted or duplicate symbol key",
        ),
        (
            vec![a.clone(), a.clone()],
            "unsorted or duplicate symbol key",
        ),
        (vec![a, b], "unreachable symbol"),
        (vec![named_key("", 0)], "invalid symbol text"),
        (vec![named_key("1x", 0)], "invalid symbol text"),
        (vec![named_key("a`x", 0)], "invalid symbol text"),
        (
            vec![named_key("x", 1 << 61)],
            "generation contains reserved bits",
        ),
        (vec![named_key("x", 2)], "inconsistent generation"),
        (vec![fresh("x", 2, 0)], "unsupported sealed identity"),
        (vec![fresh("x", 4, 0)], "unknown symbol class"),
        (vec![fresh("x", 3, 1)], "invalid or duplicate fresh rank"),
        (
            vec![fresh("x", 1, 0), fresh("y", 1, 0)],
            "invalid or duplicate fresh rank",
        ),
        (
            vec![fresh("x", 1, 1), fresh("y", 3, 0)],
            "non-contiguous fresh ranks",
        ),
        (vec![system("Plus")], "invalid System owner"),
    ] {
        reject(&pack(&keys, &[high(0)], &[own_row(0, zero())]), expected);
    }
    let mut invalid = named_key("x", 0);
    invalid[10] = b'x';
    reject(
        &pack(&[invalid], &[high(0)], &[own_row(0, zero())]),
        "invalid symbol text",
    );
}

#[test]
fn generation_removal_reservation_and_prefix_links() {
    let x = named_key("x", 0);
    for (namespace, expected) in [
        (vec![], "missing high-water mark"),
        (
            vec![high(0), high(1)],
            "invalid namespace tag or high-water mark",
        ),
        (vec![high(u64::MAX)], "gensym counter overflow"),
        (
            vec![high(0), vec![7]],
            "invalid namespace tag or high-water mark",
        ),
        (vec![high(0), link(2, 0)], "unsorted namespace"),
        (
            vec![link(3, 0), link(3, 0), high(0)],
            "unsorted or duplicate namespace link",
        ),
        (vec![link(0, 0), high(0)], "invalid active generation"),
        (vec![link(2, 1), high(0)], "invalid symbol link"),
        (vec![link(1, 0), high(0)], "removed symbol has state"),
        (
            vec![link(2, 0), high(0)],
            "reservation also has a definition",
        ),
        (vec![link(4, 0), high(1)], "invalid GC candidate"),
        (
            vec![high(0), [vec![6], text(b"Wrong`")].concat()],
            "invalid or unrelated package prefix",
        ),
        (
            vec![
                high(0),
                [vec![6], text(b"Global`")].concat(),
                [vec![6], text(b"Global`")].concat(),
            ],
            "unsorted or duplicate package",
        ),
    ] {
        reject(
            &pack(std::slice::from_ref(&x), &namespace, &[own_row(0, zero())]),
            expected,
        );
    }
    let generations = [named_key("x", 1), named_key("x", 2)];
    reject(
        &pack(&generations, &[link(0, 0), link(0, 1), high(0)], &[]),
        "duplicate active generation",
    );
    reject(
        &pack(&generations, &[link(0, 0), high(0)], &[own_row(1, zero())]),
        "inconsistent generation",
    );
    reject(
        &pack(&[system("Plus")], &[link(3, 0), high(0)], &[]),
        "System namespace override",
    );
    reject(
        &pack(&[x], &[link(1, 0), high(0)], &[]),
        "unreachable symbol",
    );
}

#[test]
fn owner_kind_dispatch_and_duplicate_rule_checks() {
    let symbols = [named_key("f", 0), named_key("g", 0)];
    let make = |rows: &[Bytes]| pack(&symbols, &[high(0)], rows);
    let single = |rows: &[Bytes]| pack(&symbols[..1], &[high(0)], rows);
    reject(
        &make(&[own_row(1, zero()), own_row(0, zero())]),
        "unsorted definition or duplicate own value",
    );
    reject(
        &single(&[own_row(0, zero()), own_row(0, zero())]),
        "unsorted definition or duplicate own value",
    );
    reject(
        &make(&[rule(1, 2, app(0, zero()))]),
        "frozen lhs does not match definition owner or kind",
    );
    for kind in [1, 3] {
        reject(
            &single(&[rule(0, kind, app(0, zero()))]),
            "frozen lhs does not match definition owner or kind",
        );
    }
    let duplicate = rule(0, 2, app(0, zero()));
    reject(
        &single(&[duplicate.clone(), duplicate]),
        "duplicate rule identity",
    );
    let keys = [named_key("f", 0), system("Blank")];
    let blank = [link(4, 0), link(0, 1)].concat();
    let rules = [rule(0, 2, app(0, blank)), rule(0, 2, app(0, zero()))];
    reject(
        &pack(&keys, &[high(0)], &rules),
        "invalid definition dispatch order",
    );
    let keys = [system("Default"), system("Plus")];
    reject(
        &pack(&keys, &[high(0)], &[rule(0, 2, app(0, link(0, 1)))]),
        "invalid user default",
    );
}

#[test]
fn alpha_equivalent_lhs_with_renamed_guards_cannot_insert_duplicate_keys() {
    let keys = [
        named_key("f", 0),
        named_key("x", 0),
        named_key("y", 0),
        system("Blank"),
        system("Pattern"),
    ];
    let guarded = |var| {
        let pattern = [link(4, 2), link(0, 4), link(0, var), link(4, 0), link(0, 3)].concat();
        [
            u32le(0),
            vec![2, 1],
            app(0, pattern),
            zero(),
            u32le(1),
            link(0, var),
        ]
        .concat()
    };
    reject(
        &pack(&keys, &[high(0)], &[guarded(1), guarded(2)]),
        "duplicate rule identity",
    );
}
