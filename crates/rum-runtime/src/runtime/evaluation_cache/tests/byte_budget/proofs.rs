use super::*;

#[test]
fn absent_proof_and_eviction_never_grow_a_table_or_its_owner_charge() {
    let mut session = Session::default();
    session.current_memory_limit = Some(1_000_000_000);
    session.note_accounting_arm();
    let missing = key(&list_with_reserved_string(10));
    assert!(session.take_call_stability_proof_for_key(missing).is_none());
    assert_eq!(assert_owner(&session), 0);

    let absent = list_with_reserved_string(10);
    cache_stable_call(&mut session, &list_with_reserved_string(1));
    for _ in 1..session.call_stability_cache.capacity() {
        cache_stable_call(&mut session, &list_with_reserved_string(1));
    }
    assert_eq!(
        session.call_stability_cache.len(),
        session.call_stability_cache.capacity()
    );
    let full = assert_owner(&session);
    session.evict_call_stability_path(&[call_parts(&absent)]);
    assert_eq!(assert_owner(&session), full);
}

#[test]
fn association_copy_on_write_and_in_place_append_charge_new_rules_and_slots() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let (mut session, target) = session_with_stable_identity_association("aliasBudget", 73);
    let alias = session.definitions[&target].own_value.clone().unwrap();
    for (k, bytes) in [(1, 7), (2, 10), (3, 33), (4, 500), (5, 30), (3, 80)] {
        let rhs = list_with_reserved_string(bytes);
        assert!(
            session
                .try_direct_association_rule_update(&target, Expr::small_integer(k), &rhs)
                .unwrap()
        );
        let current = session.definitions[&target].own_value.clone().unwrap();
        assert_ne!(key(&current), key(&alias));
        assert_hit(&mut session, &current);
        assert_owner(&session);
    }
    assert_eq!(call_parts(&alias).1.len(), 1);
    assert_eq!(
        call_parts(session.definitions[&target].own_value.as_ref().unwrap())
            .1
            .len(),
        5
    );
}

#[test]
fn association_reseeds_after_byte_clear_and_falls_back_after_oversized_edit() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let (mut session, target) = session_with_stable_identity_association("byteBudget", 71);
    let original = association_definition_cache_key(&session, &target);
    for _ in 0..2 {
        cache_stable_call(&mut session, &list_with_reserved_string(LIMIT / 2));
    }
    assert_owner(&session);
    assert!(!session.has_valid_call_stability_proof_for_key(original));
    let one = Expr::small_integer(1);
    assert!(
        session
            .try_direct_association_rule_update(&target, one.clone(), &Expr::string("ok"))
            .unwrap()
    );
    assert!(session.has_valid_call_stability_proof_for_key(original));
    assert_owner(&session);

    let large = list_with_reserved_string(LIMIT);
    assert!(
        session
            .try_direct_association_rule_update(&target, one.clone(), &large)
            .unwrap()
    );
    assert_owner(&session);
    assert!(!session.has_valid_call_stability_proof_for_key(original));
    assert!(
        !session
            .try_direct_association_rule_update(&target, one.clone(), &one)
            .unwrap()
    );
    assert_eq!(
        session
            .try_set_association_lvalue(
                association_function_lvalue(target, one.clone()),
                one.clone()
            )
            .unwrap(),
        Some(one)
    );
    assert_eq!(own_value_text(&session, &target), "Association[Rule[1, 1]]");
    seed_association_stability_proof(&mut session, &target);
    assert_owner(&session);
}

#[test]
fn append_charges_actual_capacity_after_clone_and_in_place_growth() {
    let (mut session, target) = session_with_stable_identity_list("byteAppend", 72);
    let alias = list_with_reserved_string(1000);
    session.definitions.get_mut(&target).unwrap().own_value = Some(alias.clone());
    cache_stable_call(&mut session, &alias);
    let target = Expr::Atom(Atom::Symbol(target));
    for i in 0..10 {
        let updated = session
            .try_incremental_append_to_plain_list(&target, &reserved(80 + i))
            .unwrap()
            .unwrap();
        assert_hit(&mut session, &updated);
        assert_owner(&session);
    }
    assert_eq!(call_parts(&alias).1.len(), 1);
    let updated = session
        .try_incremental_append_to_plain_list(&target, &list_with_reserved_string(LIMIT))
        .unwrap()
        .unwrap();
    assert!(!session.has_valid_call_stability_proof_for_key(key(&updated)));
    assert_owner(&session);
}
