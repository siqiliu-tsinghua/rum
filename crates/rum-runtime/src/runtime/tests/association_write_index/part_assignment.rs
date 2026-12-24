mod mixed;

use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
fn int(n: i64) -> Expr {
    Expr::small_integer(n)
}

fn finish(
    s: &mut Session,
    owner: Symbol,
    selectors: Vec<Expr>,
    value: i64,
) -> Result<Expr, EvalError> {
    let _entry = NativeStackEntry::enter();
    let admission = s.admit_association_part(&owner, false, &selectors)?;
    s.finish_part_assignment(
        owner,
        admission,
        EvaluatedPartSelectors::from_evaluated(selectors),
        int(value),
    )
}

fn seeded() -> (Session, Symbol) {
    let mut s = session_with_test_control_builtins();
    let owner = install_identity_association(&mut s, "partOwner", 4, 1..=32);
    s.bump_evaluation_epoch_for_symbol(&owner);
    seed_direct_write_proof(&mut s, &owner);
    read_two_keys_to_build_the_index(&mut s, &owner);
    assert!(!s.symbol_is_atom_evaluation_stable(&owner));
    assert!(s.stable_symbol_cache.contains_key(&owner));
    assert_eq!(s.association_lookup_work().index_builds, 1);
    (s, owner)
}

#[test]
fn invalid_paths_preserve_epoch_proof_and_index() {
    let (mut s, owner) = seeded();
    let old = current_own_value(&s, &owner);
    let before = own_args_ptr_key(&s, &owner);
    let epoch = s.evaluation_epoch;
    let work = s.association_lookup_work();
    let other_key = Expr::Atom(Atom::Symbol(Symbol::with_identity(
        SYSTEM_CONTEXT,
        "Key",
        51,
    )));
    for selectors in [
        vec![int(0)],
        vec![int(33)],
        vec![int(-33)],
        vec![int(1), int(2)],
        vec![Expr::string("missing"), int(0)],
        vec![Expr::call(other_key, vec![int(1)])],
    ] {
        assert_eq!(finish(&mut s, owner, selectors, 99).unwrap(), int(99));
        assert_eq!(s.evaluation_epoch, epoch);
        assert_eq!(current_own_value(&s, &owner), old);
        assert_eq!(own_args_ptr_key(&s, &owner), before);
        assert!(s.association_lvalue_has_valid_direct_proof(&owner));
        assert!(s.stable_symbol_cache.contains_key(&owner));
        assert_eq!(s.association_lookup_work(), work);
    }
}

#[test]
fn same_value_is_a_real_write() {
    let (mut s, owner) = seeded();
    let old = current_own_value(&s, &owner);
    let epoch = s.evaluation_epoch;
    assert_eq!(finish(&mut s, owner, vec![int(1)], 1).unwrap(), int(1));
    assert_eq!(current_own_value(&s, &owner), old);
    assert_eq!(s.evaluation_epoch, epoch + 1);
    assert!(!s.stable_symbol_cache.contains_key(&owner));
}

#[test]
fn publication_invalidates_the_owner_and_separates_lookup_indices() {
    let (mut s, owner) = seeded();
    let old = current_own_value(&s, &owner);
    let epoch = s.evaluation_epoch;
    finish(&mut s, owner, vec![int(-1)], 99).unwrap();
    assert_eq!(
        s.stable_symbol_cache.contains_key(&owner),
        false,
        "stale symbol proof after Part publication"
    );
    assert_eq!(s.evaluation_epoch, epoch + 1);
    assert!(!s.association_lvalue_has_valid_direct_proof(&owner));
    let updated = current_own_value(&s, &owner);
    assert_eq!(s.association_lookup_work().index_builds, 1);
    for _ in 0..2 {
        assert_eq!(
            s.apply_association_to_args(&updated, &[int(32)]),
            Some(int(99))
        );
        assert_eq!(s.apply_association_to_args(&old, &[int(32)]), Some(int(32)));
    }
    assert_eq!(s.association_lookup_work().index_builds, 2);
}

#[test]
fn explicit_key_stays_direct_only_for_the_raw_and_evaluated_shape() {
    let (mut s, owner) = seeded();
    let before = own_args_ptr_key(&s, &owner);
    let key = Expr::call(system_expr("Key"), vec![int(33)]);
    finish(&mut s, owner, vec![key.clone()], 6).unwrap();
    assert_eq!(own_args_ptr_key(&s, &owner), before);
    assert_eq!(s.association_lookup_work().index_builds, 1);
    let current = current_own_value(&s, &owner);
    assert_eq!(
        s.apply_association_to_args(&current, &[int(33)]),
        Some(int(6))
    );
    drop(current);
    let admission = s
        .admit_association_part(&owner, false, &[Expr::symbol("computed")])
        .unwrap();
    let _entry = NativeStackEntry::enter();
    s.finish_part_assignment(
        owner,
        admission,
        EvaluatedPartSelectors::from_evaluated(vec![key]),
        int(7),
    )
    .unwrap();
    assert_ne!(own_args_ptr_key(&s, &owner), before);
    let current = current_own_value(&s, &owner);
    assert_eq!(
        s.apply_association_to_args(&current, &[int(33)]),
        Some(int(7))
    );
}

#[test]
fn failed_publication_keeps_the_original_ancestor() {
    let mut s = session_with_test_control_builtins();
    let owner = Symbol::new(GLOBAL_CONTEXT, "tree");
    let original = render_association(vec![(
        int(1),
        Expr::call(system_expr("List"), vec![int(2)]),
    )]);
    s.definitions.entry(owner).or_default().own_value = Some(original.clone());
    let epoch = s.evaluation_epoch;
    let before = own_args_ptr_key(&s, &owner);
    s.fail_next_positional_part_assignment_after_slot_replacement(owner);
    let result = finish(&mut s, owner, vec![int(1), int(1)], 9);
    assert!(matches!(result, Err(EvalError::Cancelled)));
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[1, List[2]]]",
        "interrupted write changed an ancestor"
    );
    assert_eq!(own_args_ptr_key(&s, &owner), before);
    assert_eq!(s.evaluation_epoch, epoch);
    finish(&mut s, owner, vec![int(1), int(1)], 9).unwrap();
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[1, List[9]]]"
    );
    assert_eq!(original.to_string(), "Association[Rule[1, List[2]]]");
}

#[test]
fn low_scratch_and_output_limits_cannot_publish() {
    let (mut s, owner) = seeded();
    let before = own_args_ptr_key(&s, &owner);
    let epoch = s.evaluation_epoch;
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let limit = s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
    s.current_memory_limit = Some(limit);
    s.enforce_active_memory_limit_for_projected_bytes(0)
        .unwrap();
    assert!(
        matches!(finish(&mut s,owner,vec![int(1)],99), Err(EvalError::MemoryConstraintExceeded{limit:n}) if n==limit)
    );
    s.current_memory_limit = Some(usize::MAX);
    s.resource_limits.generated_element_limit = 34;
    assert!(matches!(
        finish(&mut s, owner, vec![int(1)], 99),
        Err(EvalError::GeneratedElementLimitExceeded { limit: 34 })
    ));
    assert_eq!(own_args_ptr_key(&s, &owner), before);
    assert_eq!(s.evaluation_epoch, epoch);
    assert!(s.association_lvalue_has_valid_direct_proof(&owner));
    s.resource_limits.generated_element_limit = 35;
    assert_eq!(finish(&mut s, owner, vec![int(1)], 99).unwrap(), int(99));
}

#[test]
fn installed_system_value_becomes_an_ordinary_definition_only_on_success() {
    for selector in [int(1), Expr::call(system_expr("Key"), vec![int(1)])] {
        let mut s = session_with_test_control_builtins();
        let owner = Symbol::system("PartAssignmentData");
        s.install_system_own_value(owner.name(), association_with_integer_keys([1]));
        finish(&mut s, owner, vec![int(0)], 9).unwrap();
        assert!(s.installed_system_own_values.contains(&owner));
        finish(&mut s, owner, vec![selector], 9).unwrap();
        assert!(!s.installed_system_own_values.contains(&owner));
        assert_eq!(
            current_own_value(&s, &owner).to_string(),
            "Association[Rule[1, 9]]"
        );
    }
}

#[test]
fn guard_failure_at_the_first_poll_cannot_install_the_sentinel() {
    let mut s = session_with_test_control_builtins();
    let owner = Symbol::new(GLOBAL_CONTEXT, "deep");
    let mut original = int(7);
    let count = NATIVE_STACK_DEPTH_POLL_STRIDE + 1;
    for _ in 0..count {
        original = render_association(vec![(Expr::string("k"), original)]);
    }
    s.definitions.entry(owner).or_default().own_value = Some(original.clone());
    let epoch = s.evaluation_epoch;
    s.resource_limits.native_stack_limit = 0;
    for selector in [Expr::string("k"), int(1)] {
        assert!(matches!(
            finish(&mut s, owner, vec![selector; count], 9),
            Err(EvalError::StackLimitExceeded { limit: 0 })
        ));
        assert_eq!(current_own_value(&s, &owner), original);
        assert_eq!(s.evaluation_epoch, epoch);
    }
}
