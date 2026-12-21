use super::*;
use crate::runtime::debug_tools::resources::{
    MemoryOwner,
    occurrence::{Bytes, session_breakdown},
};
use std::mem::size_of;

mod proofs;

const LIMIT: usize = CallStabilityCache::MAX_BYTES;

fn key(expr: &Expr) -> CallStabilityCacheKey {
    let (head, args) = call_parts(expr);
    CallStabilityCacheKey::new(head, args)
}

fn reserved(bytes: usize) -> Expr {
    let mut text = String::with_capacity(bytes);
    text.push('x');
    Expr::string(text)
}

fn list_with_reserved_string(bytes: usize) -> Expr {
    Expr::call(system_expr("List"), vec![reserved(bytes)])
}

fn assert_owner(session: &Session) -> usize {
    let walked = session.walked_memory_owner_bytes(MemoryOwner::CallStabilityCache);
    assert!(
        walked <= LIMIT,
        "call cache retains {walked} bytes, limit {LIMIT}"
    );
    assert_eq!(session.call_stability_cache.memory_proxy_bytes(), walked);
    assert_eq!(
        session_breakdown(session).field("call_stability_cache"),
        Bytes::Exact(walked)
    );
    if session.current_memory_limit.is_some() {
        session.assert_maintained_memory_accounting();
    }
    walked
}

fn assert_hit(session: &mut Session, expr: &Expr) {
    let before = session.stability_native_stack_poll_counter;
    cache_stable_call(session, expr);
    assert_eq!(session.stability_native_stack_poll_counter, before);
}

#[test]
fn small_hits_replacement_removal_and_clear_pay_each_occurrence_once() {
    let mut session = Session::default();
    session.current_memory_limit = Some(1_000_000_000);
    session.note_accounting_arm();
    let child = list_with_reserved_string(700);
    let mut items = Vec::with_capacity(19);
    items.extend([child.clone(), child.clone()]);
    let outer = Expr::call(system_expr("List"), items);
    cache_stable_call(&mut session, &outer);
    assert_eq!(session.call_stability_cache.len(), 2);
    let initial = assert_owner(&session);
    assert_hit(&mut session, &outer);
    session.call_stability_generation += 1;
    cache_stable_call(&mut session, &outer);
    assert_eq!(assert_owner(&session), initial);
    session.evict_call_stability_keys(&[key(&child)]);
    assert!(assert_owner(&session) < initial);
    assert_hit(&mut session, &outer);
    session.evict_call_stability_path(&[call_parts(&outer)]);
    assert!(session.call_stability_cache.is_empty());
    let empty = assert_owner(&session);
    cache_stable_call(&mut session, &outer);
    session.clear_evaluation_caches();
    assert_eq!(assert_owner(&session), empty);
}

#[test]
fn cached_inert_head_rechecks_rules_and_rewritten_dirty_skips_admission() {
    let mut session = Session::default();
    let matched = session.lower_text("byteRule[1]").unwrap();
    let missed = session.lower_text("byteRule[2]").unwrap();
    cache_stable_call(&mut session, &matched);
    cache_stable_call(&mut session, &missed);
    let initial = assert_owner(&session);

    session.eval_text("byteRule[1] = 7").unwrap();
    assert!(!session.cached_expr_is_evaluation_stable(&matched));
    // A cached effectful head still permits a proven argument mismatch.
    cache_stable_call(&mut session, &missed);
    assert_hit(&mut session, &missed);
    assert_eq!(assert_owner(&session), initial);

    session.eval_text("byteRule[1] = 8").unwrap();
    let fresh = session.lower_text("byteRule[3]").unwrap();
    assert!(session.cached_expr_is_evaluation_stable(&fresh));
    assert!(!session.call_stability_cache.contains_key(&key(&fresh)));
    assert!(!session.has_valid_call_stability_proof_for_key(key(&missed)));
    assert_eq!(assert_owner(&session), initial);
}

#[test]
fn oversized_entry_cannot_pin_a_large_argument_and_value_q_still_answers() {
    let mut session = Session::default();
    let small = list_with_reserved_string(80);
    let huge = list_with_reserved_string(LIMIT);
    cache_stable_call(&mut session, &small);
    let initial = assert_owner(&session);
    for _ in 0..2 {
        assert_eq!(
            session.eval_value_q(std::slice::from_ref(&huge)).unwrap(),
            system_expr("False")
        );
        assert_eq!(assert_owner(&session), initial);
        assert!(!session.call_stability_cache.contains_key(&key(&huge)));
        assert_hit(&mut session, &small);
    }
}

#[test]
fn cumulative_distinct_lists_clear_on_bytes_and_retain_the_newest() {
    let mut session = Session::default();
    session.current_memory_limit = Some(1_000_000_000);
    session.note_accounting_arm();
    let lists: Vec<_> = (0..8)
        .map(|_| list_with_reserved_string(LIMIT / 3))
        .collect();
    for (index, list) in lists.iter().enumerate() {
        cache_stable_call(&mut session, list);
        assert_owner(&session);
        assert_hit(&mut session, list);
        assert_eq!(session.call_stability_cache.len(), 1 + index % 2);
        if index >= 2 {
            assert!(
                !session
                    .call_stability_cache
                    .contains_key(&key(&lists[index - 2]))
            );
        }
    }
}

#[test]
fn held_head_and_unvisited_spare_slots_count_toward_admission() {
    let mut session = Session::default();
    for hidden in [
        Expr::call(reserved(LIMIT), vec![]),
        Expr::call(
            Expr::symbol("hidden"),
            Vec::with_capacity(LIMIT / size_of::<Expr>()),
        ),
    ] {
        let held = Expr::call(system_expr("HoldComplete"), vec![hidden]);
        assert!(session.cached_expr_is_evaluation_stable(&held));
        assert_eq!(assert_owner(&session), 0);
    }
}

#[test]
fn signed_integer_and_rational_payloads_match_the_occurrence_walk() {
    use rum_core::IntValue;
    let mut session = Session::default();
    let mut args = Vec::new();
    for exponent in [7, 15, 63, 71, 255, 1023] {
        let boundary = BigInt::from(1) << exponent as usize;
        for value in [boundary.clone(), -boundary] {
            for delta in -1..=1 {
                let n = &value + BigInt::from(delta);
                args.push(Expr::Atom(Atom::Integer(IntValue::Big(Box::new(
                    n.clone(),
                )))));
                args.push(Expr::rational(Rational::new(n, BigInt::from(131)).unwrap()));
            }
        }
    }
    cache_stable_call(&mut session, &Expr::call(system_expr("List"), args));
    assert_owner(&session);
}

#[test]
fn an_oversized_literal_prefix_does_not_mask_a_trailing_nothing() {
    let mut session = Session::default();
    let list = Expr::call(
        system_expr("List"),
        vec![reserved(LIMIT), system_expr("Nothing")],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&list));
    assert_eq!(assert_owner(&session), 0);
}

#[test]
fn held_uncached_dag_counts_each_occurrence_without_recursive_descent() {
    let mut session = Session::default();
    let mut value = list_with_reserved_string(500);
    for _ in 0..20 {
        value = Expr::call(Expr::symbol("h"), vec![value.clone(), value]);
    }
    let held = Expr::call(system_expr("HoldComplete"), vec![value]);
    assert!(session.cached_expr_is_evaluation_stable(&held));
    assert_eq!(assert_owner(&session), 0);
}

#[test]
fn map_capacity_counts_even_when_the_payload_alone_would_fit() {
    let mut session = Session::default();
    let small = list_with_reserved_string(1);
    cache_stable_call(&mut session, &small);
    let overhead = assert_owner(&session) - 1;
    session.clear_evaluation_caches();

    let exact = list_with_reserved_string(LIMIT - overhead);
    cache_stable_call(&mut session, &exact);
    assert_eq!(assert_owner(&session), LIMIT);
    assert_hit(&mut session, &exact);
    session.clear_evaluation_caches();

    let over = list_with_reserved_string(LIMIT - overhead + 1);
    assert!(session.cached_expr_is_evaluation_stable(&over));
    assert_owner(&session);
    assert!(session.call_stability_cache.is_empty());
    cache_stable_call(&mut session, &small);
    assert_hit(&mut session, &small);
}

#[test]
fn two_thousand_integer_lists_reach_the_byte_cap_before_the_count_cap() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let args = SharedArgs::new((0..2_000).map(Expr::small_integer).collect());
    let first = Expr::call_with_shared_args(system_expr("List"), args.clone());
    cache_stable_call(&mut session, &first);
    let limit = LIMIT / (args.len() * size_of::<Expr>());
    for _ in 0..limit {
        let next = Expr::call_with_shared_args(system_expr("List"), args.clone());
        cache_stable_call(&mut session, &next);
        if !session.call_stability_cache.contains_key(&key(&first)) {
            assert_hit(&mut session, &next);
            assert_eq!(session.call_stability_cache.len(), 1);
            break;
        }
    }
    assert_owner(&session);
    assert!(!session.call_stability_cache.contains_key(&key(&first)));
}
