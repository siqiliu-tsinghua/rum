//! Local boundaries hidden by earlier peaks and by the VM check before Build.
//! These checks call only the arithmetic and selection primitives.
use super::*;
use crate::runtime::debug_tools::resources::occurrence::{self, Bytes};
use rum_core::{Atom, Symbol};

fn list(items: Vec<Expr>) -> Expr {
    Expr::call(system_expr("List"), items)
}

fn arm() -> (Session, usize) {
    let mut s = Session::new();
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let base = s.checkpoint_memory_proxy_bytes().unwrap();
    assert_eq!(
        occurrence::session_breakdown(&s).total(),
        Bytes::Exact(base)
    );
    (s, base)
}

fn refused(result: Result<(), EvalError>, expected: usize) {
    assert!(matches!(
        result,
        Err(EvalError::MemoryConstraintExceeded { limit }) if limit == expected
    ));
}

#[test]
fn empty_reserve_and_non_record_publication_are_checked_locally() {
    let (mut s, base) = arm();
    for delta in [-1, 0, 1] {
        let mut prefix = Prefix::default();
        let mut values = vec![];
        let limit = base.checked_add_signed(delta).unwrap();
        s.current_memory_limit = Some(limit);
        let admission = s.reserve_extract_result(&mut prefix, 0, &mut values);
        if delta < 0 {
            refused(admission, limit)
        } else {
            admission.unwrap()
        }
        assert_eq!(values.capacity(), 0);
        for (n, occupied, peak) in [(0, 0, 75), (1, 32, 171), (3, 3 * 4128, 12651)] {
            let prefix = Prefix {
                plan: n * 64,
                capacity: n,
                occupied,
            };
            let limit = (base + peak).checked_add_signed(delta).unwrap();
            s.current_memory_limit = Some(limit);
            let admission = s.admit_extract_publication(&prefix, &system_expr("List"), n);
            if delta < 0 {
                refused(admission, limit)
            } else {
                admission.unwrap()
            }
        }
    }
}

#[test]
fn invalid_counts_and_saturated_or_unrepresentable_offers_always_refuse() {
    let (s, _) = arm();
    const MAX: usize = usize::MAX;
    let impossible = Prefix {
        plan: MAX,
        capacity: 1,
        occupied: 1,
    };
    assert_eq!(impossible.live(1), None);
    let mut values = Vec::new();
    for n in [MAX, MAX / 64 + 1, MAX / 64, (isize::MAX as usize) / 32 + 1] {
        refused(
            s.reserve_extract_result(&mut Prefix::default(), n, &mut values),
            MAX,
        );
        assert_eq!(values.capacity(), 0);
    }
    for amount in [None, Some(MAX), Some(MAX - 1)] {
        refused(s.admit_extract_bytes(amount), MAX);
    }
    let one = list(vec![Expr::small_integer(1)]);
    for (capacity, occupied, plan, len) in [
        (1, 0, 0, 2),
        (MAX, 0, 0, 0),
        (1, MAX, 1, 1),
        (1, MAX - 34, 0, 1),
        (1, MAX - 64, 0, 1),
    ] {
        let mut prefix = Prefix {
            capacity,
            occupied,
            plan,
        };
        refused(
            s.admit_extract_selection(&mut prefix, &one, &[selector()], len),
            MAX,
        );
        assert_eq!(prefix.occupied, occupied);
        refused(
            s.admit_extract_publication(&prefix, &system_expr("List"), len),
            MAX,
        );
    }
    let mut prefix = Prefix::default();
    for i in [isize::MIN, -1, 0, 2, isize::MAX] {
        let invalid = [PartSelector::Single(AtomicPartSpec::Index(i))];
        refused(
            s.admit_extract_selection(&mut prefix, &one, &invalid, 0),
            MAX,
        );
    }
    refused(s.admit_extract_selection(&mut prefix, &one, &[], 0), MAX);
}

fn selector() -> PartSelector {
    PartSelector::Single(AtomicPartSpec::Index(1))
}

fn measured(value: &Expr) -> usize {
    let bytes = retained_expr_bytes(value);
    assert_eq!(occurrence::expression(value), Bytes::Exact(bytes));
    bytes
}

fn repeat_child(child: Expr, source_bytes: usize, clone_bytes: usize) {
    assert_eq!(measured(&child), source_bytes);
    let source = list(vec![child]);
    let (mut s, base) = arm();
    let mut prefix = Prefix {
        plan: 192,
        capacity: 3,
        occupied: 0,
    };
    for k in 0..3 {
        // Selection boundaries remain separate even for equal offers.
        let peak = 192 + k * source_bytes + (3 - k) * 32 + 2 * source_bytes;
        for delta in [-1, 1, 0] {
            let limit = (base + peak).checked_add_signed(delta).unwrap();
            s.current_memory_limit = Some(limit);
            prefix.occupied = k * source_bytes;
            let result = s.admit_extract_selection(&mut prefix, &source, &[selector()], k);
            if delta < 0 {
                refused(result, limit);
                assert_eq!(prefix.occupied, k * source_bytes);
            } else {
                result.unwrap();
                assert_eq!(prefix.occupied, (k + 1) * source_bytes);
            }
        }
        let value = apply_part_selectors(&mut s, &source, &[selector()]).unwrap();
        assert_eq!(measured(&value), clone_bytes);
        if let (Expr::Call { args, .. }, Expr::Call { args: result, .. }) = (&source, &value) {
            let Expr::Call { args: original, .. } = &args[0] else {
                panic!("expected shared child")
            };
            assert!(SharedArgs::ptr_eq(original, result));
        }
    }
    for delta in [-1, 0, 1] {
        let limit = (base + 192 + 3 * source_bytes + 75)
            .checked_add_signed(delta)
            .unwrap();
        s.current_memory_limit = Some(limit);
        let result = s.admit_extract_publication(&prefix, &system_expr("List"), 3);
        if delta < 0 {
            refused(result, limit)
        } else {
            result.unwrap()
        }
    }
}

#[test]
fn two_real_copies_spare_string_capacity_and_repeated_shared_edges() {
    let spare = || {
        let mut text = String::with_capacity(4096);
        text.push('x');
        Expr::string(text)
    };
    repeat_child(spare(), 4128, 33);
    let mut children = Vec::with_capacity(3);
    children.push(spare());
    let shared = Expr::call(system_expr("f"), children);
    let w = 32 + 40 + 3 * 32 + 4096;
    repeat_child(shared.clone(), w, w);
    repeat_child(list(vec![shared.clone(), shared]), 75 + 2 * w, 75 + 2 * w);
}

#[test]
fn signed_payloads_malformed_byte_arrays_and_nested_spare_match_occurrence() {
    let mut nested = Expr::small_integer(i64::MIN);
    for _ in 0..96 {
        let mut children = Vec::with_capacity(4);
        children.push(nested);
        nested = list(children);
    }
    for child in [
        Expr::integer("-1180591620717411303425".parse().unwrap()),
        Expr::integer("1180591620717411303424".parse().unwrap()),
        Expr::call(system_expr("ByteArray"), vec![Expr::string("not=base64")]),
        Expr::call(
            system_expr("ByteArray"),
            vec![list(vec![Expr::small_integer(-5)])],
        ),
        nested,
    ] {
        let w = measured(&child);
        repeat_child(child, w, w);
    }
}

#[test]
fn every_list_must_be_an_ordinary_system_list() {
    for bad in 0..3 {
        let make = |at, items| {
            if at == bad {
                Expr::call(
                    Expr::Atom(Atom::Symbol(Symbol::with_identity("System`", "List", 71))),
                    items,
                )
            } else {
                list(items)
            }
        };
        let source = make(0, vec![Expr::small_integer(1)]);
        let positions = make(1, vec![make(2, vec![Expr::small_integer(1)])]);
        assert!(restricted_positions(&SharedArgs::from(vec![source, positions])).is_none());
    }
}
