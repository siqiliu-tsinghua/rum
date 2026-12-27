use super::{FreshClass, MAX_SERIAL, reserve};
use crate::runtime::{Atom, Expr, GLOBAL_CONTEXT, Session, Symbol};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

const CLASSES: [FreshClass; 3] = [FreshClass::Local, FreshClass::Sealed, FreshClass::Alpha];

#[test]
fn timed_reservations_and_ordinary_mints_share_each_class_counter() {
    use std::time::{Duration, Instant};
    for class in CLASSES {
        assert!(std::ptr::eq(
            class.counter(),
            FreshClass::counters()[class as usize]
        ));
        assert!(class.reserve_before(1, Instant::now()).is_none());
        let minted = class.mint().unwrap();
        let before = class.last_serial();
        assert!(before >= minted & MAX_SERIAL);
        let reserved = class
            .reserve_before(3, Instant::now() + Duration::from_secs(2))
            .unwrap();
        let first = reserved.identity(0).unwrap();
        let last = reserved.identity(2).unwrap();
        assert_eq!(FreshClass::from_fresh_id(first), Some(class));
        assert!(first > (class.tag() | before));
        assert_eq!(last, first + 2);
        assert!(class.last_serial() >= (last & MAX_SERIAL));
        assert!(class.mint().unwrap() > last);
    }
}

#[test]
fn named_generations_compare_across_sessions_but_resolve_locally() {
    let mut left = Session::new();
    let mut right = Session::new();
    let active = |s: &Session| s.resolve_symbol_name("x", true).unwrap();
    let original = active(&left);
    assert_eq!(original, active(&right));
    assert_eq!(original.identity(), None);
    for generation in 1..=2 {
        let old = active(&left);
        left.eval_text("Remove[x]").unwrap();
        let new = active(&left);
        assert_eq!(new.identity(), Some(generation));
        assert_eq!(new.interned_id(), original.interned_id());
        assert_ne!(old, new);
        assert_eq!(old, active(&right));
        right.eval_text("Remove[x]").unwrap();
        assert_eq!(new, active(&right));
        left.eval_text("x = 42").unwrap();
        assert_eq!(
            left.definition_own_value(&new),
            Some(Expr::small_integer(42))
        );
        assert_eq!(right.definition_own_value(&new), None);
    }
}

#[test]
fn removing_any_fresh_class_leaves_the_named_generation_untouched() {
    for tag in [1_u64 << 61, 1 << 62, 1 << 63] {
        let mut session = Session::new();
        session.eval_text("Remove[x]").unwrap();
        let active = session.resolve_symbol_name("x", true).unwrap();
        let fresh = Symbol::with_identity(GLOBAL_CONTEXT, "x", tag | 57);
        session
            .eval_remove(&[Expr::Atom(Atom::Symbol(fresh))])
            .unwrap();
        assert!(session.removed_symbols.contains(&fresh));
        assert_eq!(session.resolve_symbol_name("x", true), Some(active));
        session.eval_text("Remove[x]").unwrap();
        assert_eq!(
            session.resolve_symbol_name("x", true).unwrap().identity(),
            Some(2)
        );
    }
}

#[test]
fn sealed_registration_is_disjoint_across_sessions() {
    let register = || {
        let mut session = Session::new();
        session
            .eval_text("DefinePackage[\"Scope`\", helper = 1]")
            .unwrap();
        session.sealed_units[0].private_index["helper"]
    };
    let first = register();
    let second = register();
    assert_eq!(first.interned_id(), second.interned_id());
    assert!(first < second, "{first:?} and {second:?}");
}

#[test]
fn tags_are_exclusive_and_payload_zero_is_never_issued() {
    for (bit, class) in (61..=63).zip(CLASSES) {
        assert_eq!(class.tag(), 1_u64 << bit);
        let id = class.mint().unwrap();
        assert_eq!(id & !MAX_SERIAL, class.tag());
        assert_ne!(id & MAX_SERIAL, 0);
        assert_eq!(FreshClass::from_fresh_id(id), Some(class));
        assert_eq!(FreshClass::from_fresh_id(class.tag()), None);
    }
    for bits in [0, 3, 5, 6, 7] {
        assert_eq!(FreshClass::from_fresh_id((bits << 61) | 1), None);
    }
}

#[test]
fn reservations_stop_at_last_serial_and_never_partially_advance() {
    for class in CLASSES {
        let counter = AtomicU64::new(MAX_SERIAL - 2);
        for count in [3, u64::MAX] {
            assert!(reserve(&counter, class, count).is_none());
            assert_eq!(counter.load(Ordering::Relaxed), MAX_SERIAL - 2);
        }
        let pair = reserve(&counter, class, 2).unwrap();
        assert_eq!(pair.identity(0), Some(class.tag() | (MAX_SERIAL - 1)));
        assert_eq!(pair.identity(1), Some(class.tag() | MAX_SERIAL));
        assert_eq!(pair.identity(2), None);
        assert_eq!(pair.identity(u64::MAX), None);
        assert!(reserve(&counter, class, 1).is_none());
        assert_eq!(reserve(&counter, class, 0).unwrap().identity(0), None);
        assert_eq!(counter.load(Ordering::Relaxed), MAX_SERIAL);
    }
}

#[test]
fn concurrent_mints_and_imports_reserve_disjoint_process_ranges() {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let threads = (0..8)
        .map(|worker| {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut ids = Vec::new();
                barrier.wait();
                for round in 0..64 {
                    for class in CLASSES {
                        if (worker + round) % 2 == 0 {
                            ids.push(class.mint().unwrap());
                        } else {
                            let block = class.reserve(7).unwrap();
                            let start = block.identity(0).unwrap();
                            for rank in 0..7 {
                                let id = block.identity(rank).unwrap();
                                assert_eq!(id, start + rank);
                                assert_eq!(FreshClass::from_fresh_id(id), Some(class));
                                ids.push(id);
                            }
                        }
                    }
                }
                ids
            })
        })
        .collect::<Vec<_>>();
    let mut all = BTreeSet::new();
    for thread in threads {
        for id in thread.join().unwrap() {
            assert!(all.insert(id), "allocator repeated {id}");
        }
    }
    assert_eq!(all.len(), 8 * 32 * 3 * 8);
    for class in CLASSES {
        let next = class.mint().unwrap();
        assert!(
            all.iter()
                .filter(|id| **id & !MAX_SERIAL == class.tag())
                .all(|id| *id < next)
        );
    }
}

#[test]
fn remove_refuses_to_cross_the_generation_boundary() {
    let mut session = Session::new();
    let key = (GLOBAL_CONTEXT.to_owned(), "x".to_owned());
    session
        .symbol_generations
        .insert(key.clone(), MAX_SERIAL - 1);
    session.eval_text("Remove[x]").unwrap();
    let last = session.resolve_symbol_name("x", true).unwrap();
    assert_eq!(last.identity(), Some(MAX_SERIAL));
    session.eval_text("x = 4").unwrap();
    assert!(session.remove_symbol_state(&last).is_err());
    assert_eq!(session.symbol_generations[&key], MAX_SERIAL);
    assert!(!session.removed_symbols.contains(&last));
    assert_eq!(
        session.definition_own_value(&last),
        Some(Expr::small_integer(4))
    );
}
