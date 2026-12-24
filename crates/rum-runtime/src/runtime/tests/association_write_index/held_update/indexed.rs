use super::*;

fn prepared() -> (Session, Symbol) {
    let mut s = session();
    // Keep the generated owner's writes disjoint from the keys' proof lane.
    let owner = install_identity_association(&mut s, "wide", 47, 1..=512);
    seed_direct_write_proof(&mut s, &owner);
    read_two_keys_to_build_the_index(&mut s, &owner);
    (s, owner)
}

fn key(n: i64) -> Expr {
    Expr::call(system_expr("Key"), vec![Expr::small_integer(n)])
}

fn lookup(s: &mut Session, root: &Expr, n: i64) -> Option<Expr> {
    s.apply_association_to_args(root, &[Expr::small_integer(n)])
}

#[test]
fn indexed_updates_reuse_the_proven_owner_and_its_positions() {
    let _entry = NativeStackEntry::enter();
    let (mut s, owner) = prepared();
    let before = own_args_ptr_key(&s, &owner);
    let work = s.association_lookup_work();
    for (selector, n) in [(key(2), 8), (Expr::small_integer(-2), 9), (key(2), 10)] {
        let store = limits::pending(&mut s, owner, vec![selector]).unwrap();
        let answer = Expr::small_integer(n);
        assert_eq!(store.commit(&mut s, answer.clone()).unwrap(), answer);
        assert_eq!(
            own_args_ptr_key(&s, &owner),
            before,
            "replaced the proven buffer"
        );
        assert!(s.association_lvalue_has_valid_direct_proof(&owner));
    }
    let after = s.association_lookup_work();
    assert_eq!(after.index_builds, work.index_builds);
    // Two reads by key, plus three indexed replacements.
    assert_eq!(after.indexed_probes - work.indexed_probes, 5);
    let root = current_own_value(&s, &owner);
    for (k, v) in [(1, 1), (2, 10), (511, 9), (512, 512)] {
        assert_eq!(lookup(&mut s, &root, k), Some(Expr::small_integer(v)));
    }
}

#[test]
fn updating_a_rebound_wide_owner_uses_the_selected_snapshot() {
    let _entry = NativeStackEntry::enter();
    let (mut s, owner) = prepared();
    let store = limits::pending(&mut s, owner, vec![key(32)]).unwrap();
    install_identity_association(&mut s, "wide", 47, 33..=544);
    seed_direct_write_proof(&mut s, &owner);
    store.commit(&mut s, Expr::small_integer(99)).unwrap();
    let root = current_own_value(&s, &owner);
    assert_eq!(
        lookup(&mut s, &root, 1).unwrap().to_string(),
        "1",
        "captured owner"
    );
    assert_eq!(lookup(&mut s, &root, 32), Some(Expr::small_integer(99)));
    assert_eq!(
        lookup(&mut s, &root, 544),
        Some(missing_key_absent_expr(Expr::small_integer(544)))
    );
}

#[test]
fn a_late_limit_and_direct_rollback_leave_the_owner_readable() {
    let _entry = NativeStackEntry::enter();
    let (mut s, owner) = prepared();
    let before = own_args_ptr_key(&s, &owner);
    let epoch = s.evaluation_epoch;
    let store = limits::pending(&mut s, owner, vec![key(32)]).unwrap();
    s.resource_limits.generated_element_limit = 514;
    assert!(matches!(
        store.commit(&mut s, Expr::small_integer(99)),
        Err(EvalError::GeneratedElementLimitExceeded { limit: 514 })
    ));
    s.resource_limits.generated_element_limit = 515;
    let store = limits::pending(&mut s, owner, vec![key(32)]).unwrap();
    s.fail_next_direct_association_update_after_mutation(owner);
    assert!(matches!(
        store.commit(&mut s, Expr::small_integer(99)),
        Err(EvalError::Cancelled)
    ));
    assert_eq!(own_args_ptr_key(&s, &owner), before);
    assert_eq!(s.evaluation_epoch, epoch);
    let root = current_own_value(&s, &owner);
    assert_eq!(lookup(&mut s, &root, 32), Some(Expr::small_integer(32)));
    assert_eq!(lookup(&mut s, &root, 1), Some(Expr::small_integer(1)));
}

#[test]
fn indexed_copy_on_write_keeps_aliases_separate() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let owner = install_identity_association(&mut s, "wide", 47, 1..=64);
    seed_direct_write_proof(&mut s, &owner);
    read_two_keys_to_build_the_index(&mut s, &owner);
    let alias = current_own_value(&s, &owner);
    let before = own_args_ptr_key(&s, &owner);
    let store = limits::pending(&mut s, owner, vec![key(32)]).unwrap();
    store.commit(&mut s, Expr::small_integer(99)).unwrap();
    let root = current_own_value(&s, &owner);
    assert_ne!(own_args_ptr_key(&s, &owner), before);
    assert!(s.association_lvalue_has_valid_direct_proof(&owner));
    assert_eq!(lookup(&mut s, &alias, 32), Some(Expr::small_integer(32)));
    assert_eq!(lookup(&mut s, &root, 32), Some(Expr::small_integer(99)));
    assert_eq!(lookup(&mut s, &root, 64), Some(Expr::small_integer(64)));
}
