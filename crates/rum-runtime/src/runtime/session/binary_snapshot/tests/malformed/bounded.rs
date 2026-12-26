use super::*;
use crate::runtime::scoping::identity::FreshClass;
use crate::runtime::{Attribute, AttributeSet};

fn local(name: &str) -> Bytes {
    [text(b"Global`"), text(name.as_bytes()), link(1, 0)].concat()
}

fn system(name: &str) -> Bytes {
    [text(b"System`"), text(name.as_bytes()), vec![0; 9]].concat()
}

fn down(owner: usize, arg: Bytes) -> Bytes {
    [
        u32le(owner),
        vec![2, 1],
        link(4, 1),
        link(0, owner),
        arg,
        zero(),
        u32le(0),
    ]
    .concat()
}

#[test]
fn invalid_definitions_do_not_consume_names_or_ids() {
    const FLAG: &str = "RUM_TEST_V1_EARLY_DEFINITIONS";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::bounded::invalid_definitions_do_not_consume_names_or_ids",
            FLAG,
            "1",
        );
        return;
    }

    let mut protected = AttributeSet::empty();
    protected.insert(Attribute::Protected);
    let check = |bytes: Bytes, expected, probe: &str| {
        let mut stage = Session::new();
        stage.set_attribute_set_for_symbol(named("protectedOwner"), protected);
        let before = named(&format!("before{probe}")).interned_id();
        let serial = FreshClass::Local.last_serial();
        let error = import(&bytes, stage).err();
        let after = named(&format!("after{probe}")).interned_id();
        assert_eq!(error, Some(expected), "{probe}");
        assert_eq!(
            (after - before, FreshClass::Local.last_serial() - serial),
            (1, 0),
            "{probe}"
        );
    };
    let keys = [local("badTag"), named_key("otherHead", 0)];
    check(
        pack(
            &keys,
            &[high(0)],
            &[[
                u32le(0),
                vec![2, 1],
                link(4, 1),
                link(0, 1),
                link(0, 0),
                zero(),
                u32le(0),
            ]
            .concat()],
        ),
        "frozen lhs does not match definition owner or kind",
        "Tag",
    );
    check(
        pack(
            &[local("dup")],
            &[high(0)],
            &[down(0, zero()), down(0, zero())],
        ),
        "duplicate rule identity",
        "Duplicate",
    );
    let pattern = |index| {
        [
            link(4, 2),
            link(0, 4),
            link(0, index),
            link(4, 0),
            link(0, 3),
        ]
        .concat()
    };
    let guarded = |index| {
        let mut row = down(0, pattern(index));
        row.truncate(row.len() - 4);
        [row, u32le(1), link(0, index)].concat()
    };
    check(
        pack(
            &[
                local("duplicatePatterns"),
                named_key("vx", 0),
                named_key("vy", 0),
                system("Blank"),
                system("Pattern"),
            ],
            &[high(0)],
            &[guarded(1), guarded(2)],
        ),
        "duplicate rule identity",
        "Alpha",
    );
    check(
        pack(
            &[local("outOfOrder"), system("Blank")],
            &[high(0)],
            &[down(0, [link(4, 0), link(0, 1)].concat()), down(0, zero())],
        ),
        "invalid definition dispatch order",
        "Order",
    );
    check(
        pack(
            &[local("invalidDefault"), system("Default")],
            &[high(0)],
            &[own_row(0, zero()), down(1, zero())],
        ),
        "invalid user default",
        "Default",
    );
    let keys = [local("fresh"), named_key("protectedOwner", 0)];
    check(
        pack(&keys, &[high(0)], &[own_row(1, link(0, 0))]),
        "protected definition",
        "Protected",
    );
    check(
        pack(&keys, &[link(2, 1), high(0)], &[own_row(0, zero())]),
        "protected namespace override",
        "Reservation",
    );
    check(
        pack(
            &[
                local("fresh"),
                named_key("protectedOwner", 0),
                system("Default"),
            ],
            &[high(0)],
            &[own_row(0, zero()), down(2, link(0, 1))],
        ),
        "System or protected override",
        "ProtectedDefault",
    );
}

const STAGED: usize = 128 * 1024 * 1024;
const MEMORY: &str = "restored definitions exceed memory limit";

fn armed(limit: usize) -> Session {
    let mut stage = Session::new();
    stage.resource_limits.eval_memory_limit = Some(limit);
    stage.begin_top_level_interrupt_budget();
    stage
}

// The occurrence proxy charges each Symbol's spelling, even when the
// interner stores only one copy. Leave a final String to tune one byte.
fn repeated(count: usize, fill: usize) -> Bytes {
    let value = [
        link(4, count + 1),
        link(0, 0).repeat(count + 1),
        vec![1],
        text(&vec![b'!'; fill]),
    ]
    .concat();
    pack(
        &[named_key(&"s".repeat(32768), 0)],
        &[high(0)],
        &[own_row(0, value)],
    )
}

#[test]
fn held_memory_cap_is_inclusive_and_counts_repeated_symbols() {
    let retained = |n| {
        import(&repeated(n, 0), armed(usize::MAX))
            .unwrap()
            .current_memory_proxy_bytes_for_test()
    };
    let fixed = retained(0);
    let per_symbol = retained(1) - fixed;
    let n = (STAGED - fixed) / per_symbol;
    let remainder = (STAGED - fixed) % per_symbol;
    let exact = repeated(n, remainder);
    let session = import(&exact, armed(usize::MAX)).unwrap();
    assert_eq!(session.current_memory_limit, Some(usize::MAX));
    assert_eq!(session.checkpoint_memory_proxy_bytes(), Some(STAGED));
    assert_eq!(session.current_memory_proxy_bytes_for_test(), STAGED);
    assert_eq!(encode(&session).unwrap(), exact);
    let over = repeated(n, remainder + 1);
    for stage in [Session::new(), armed(usize::MAX)] {
        assert!(matches!(import(&over, stage), Err(MEMORY)));
    }
    for (active, configured) in [(STAGED - 1, STAGED), (STAGED, STAGED - 1)] {
        let mut stage = armed(active);
        stage.resource_limits.eval_memory_limit = Some(configured);
        assert!(matches!(import(&exact, stage), Err(MEMORY)));
    }
}

#[test]
fn baseline_limit_precedes_any_import_side_effect() {
    const FLAG: &str = "RUM_TEST_V1_BASELINE";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::bounded::baseline_limit_precedes_any_import_side_effect",
            FLAG,
            "1",
        );
        return;
    }
    let bytes = pack(
        &[local("beyondBaseline")],
        &[high(0)],
        &[own_row(0, zero())],
    );
    for armed_first in [false, true] {
        let mut stage = armed(usize::MAX);
        if armed_first {
            stage.current_memory_limit = Some(1);
        } else {
            stage.resource_limits.eval_memory_limit = Some(1);
        }
        let before = named(&format!("markBefore{armed_first}")).interned_id();
        let serial = FreshClass::Local.last_serial();
        assert!(matches!(import(&bytes, stage), Err(MEMORY)));
        assert_eq!(FreshClass::Local.last_serial(), serial);
        assert_eq!(
            named(&format!("markAfter{armed_first}")).interned_id(),
            before + 1
        );
    }
}

#[test]
fn no_partial_reservation_if_the_other_class_is_already_exhausted() {
    use crate::runtime::scoping::identity::MAX_SERIAL;
    const FLAG: &str = "RUM_TEST_V1_EXHAUST_BOTH";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::bounded::no_partial_reservation_if_the_other_class_is_already_exhausted",
            FLAG,
            "1",
        );
        return;
    }
    let alpha = FreshClass::Alpha;
    let bytes = pack(
        &[
            local("left"),
            [text(b"Global`"), text(b"right"), link(3, 0)].concat(),
        ],
        &[high(0)],
        &[own_row(0, link(0, 1))],
    );
    alpha.reserve(MAX_SERIAL - alpha.last_serial()).unwrap();
    let stage = Session::new();
    let serial = FreshClass::Local.last_serial();
    let before = named("probeBothBefore").interned_id();
    assert_eq!(
        import(&bytes, stage).err(),
        Some("fresh identity space exhausted")
    );
    assert_eq!(serial, FreshClass::Local.last_serial());
    assert_eq!(named("probeBothAfter").interned_id(), before + 1);
}

#[test]
fn a_protected_unallocated_handle_cannot_be_overwritten_with_a_fresh_rank() {
    const FLAG: &str = "RUM_TEST_V1_FUTURE_PROTECTED";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::bounded::a_protected_unallocated_handle_cannot_be_overwritten_with_a_fresh_rank",
            FLAG,
            "1",
        );
        return;
    }
    let mut stage = Session::new();
    // Even if a trusted embedder manufactured an out-of-range identity,
    // importing its next rank may not bypass the target protection check.
    let class = FreshClass::Local;
    let serial = class.last_serial();
    assert!(class.reserve_before(1, std::time::Instant::now()).is_none());
    assert_eq!(class.last_serial(), serial);
    let handle = Symbol::with_identity(GLOBAL_CONTEXT, "forged", class.tag() | (serial + 1));
    stage.set_attribute_set_for_symbol(handle, AttributeSet::from_attribute(Attribute::Protected));
    let bytes = pack(&[local("forged")], &[high(0)], &[own_row(0, zero())]);
    assert_eq!(
        import(&bytes, stage).err(),
        Some("unallocated fresh identity")
    );
    assert_eq!(class.last_serial(), serial);
}
