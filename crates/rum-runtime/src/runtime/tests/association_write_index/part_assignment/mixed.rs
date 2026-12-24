use super::*;

#[test]
fn native_assignment_preserves_owner_identity_and_uses_both_routes() {
    let _entry = NativeStackEntry::enter();
    let mut s = session_with_test_control_builtins();
    let plain = install_association(&mut s, "partRoot", [10]);
    let owner = install_identity_association(&mut s, "partRoot", 42, [1, 2]);
    let part = |selector| {
        Expr::call(
            system_expr("Part"),
            vec![Expr::Atom(Atom::Symbol(owner)), selector],
        )
    };
    assert_eq!(
        s.try_set_association_lvalue(part(int(-1)), int(8)).unwrap(),
        Some(int(8))
    );
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        "Association[Rule[1, 1], Rule[2, 8]]"
    );
    let nested = Expr::call(system_expr("List"), vec![current_own_value(&s, &owner)]);
    s.definitions.entry(owner).or_default().own_value = Some(nested);
    let lhs = Expr::call(
        system_expr("Part"),
        vec![Expr::Atom(Atom::Symbol(owner)), int(1), Expr::string("k")],
    );
    assert_eq!(
        s.try_set_association_lvalue(lhs.clone(), int(7)).unwrap(),
        None
    );
    assert_eq!(
        s.try_set_positional_part_lvalue(lhs, int(7)).unwrap(),
        Some(int(7))
    );
    assert_eq!(
        current_own_value(&s, &owner).to_string(),
        r#"List[Association[Rule[1, 1], Rule[2, 8], Rule["k", 7]]]"#
    );
    assert_eq!(
        current_own_value(&s, &plain).to_string(),
        "Association[Rule[10, 10]]"
    );
}

#[test]
fn literal_bundles_disambiguate_deep_compound_keys_after_indexing() {
    let mut s = session_with_test_control_builtins();
    let owner = Symbol::new(GLOBAL_CONTEXT, "wide");
    let key = |n| (0..32).fold(int(n), |v, _| Expr::call(Expr::symbol("f"), vec![v]));
    let mut rules: Vec<_> = (0..32)
        .map(|i| Expr::call(system_expr("Rule"), vec![key(i), int(i)]))
        .collect();
    rules.push(Expr::call(
        system_expr("RuleDelayed"),
        vec![key(2), int(77)],
    ));
    let literal = Expr::call(
        system_expr("Association"),
        vec![Expr::call(system_expr("List"), rules)],
    );
    let parent = Expr::call(system_expr("RuleDelayed"), vec![int(0), literal]);
    s.definitions.entry(owner).or_default().own_value =
        Some(Expr::call(system_expr("Association"), vec![parent]));
    finish(&mut s, owner, vec![int(1), int(-1)], 9).unwrap();
    let stored = current_own_value(&s, &owner);
    let outer = association_entry_forms_from_expr(&stored).unwrap();
    assert!(!outer[0].delayed);
    let entries = association_entry_forms_from_expr(&outer[0].value).unwrap();
    assert_eq!(entries.len(), 32);
    for (i, entry) in entries.iter().enumerate() {
        assert_eq!(entry.key, key(i as i64));
        assert_eq!(
            entry.value,
            int(match i {
                2 => 77,
                31 => 9,
                _ => i as i64,
            })
        );
        assert_eq!(entry.delayed, i == 2);
    }
}

#[test]
fn mixed_path_publishes_or_unwinds_on_a_two_mib_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut s = session_with_test_control_builtins();
            let owner = Symbol::new(GLOBAL_CONTEXT, "mixed");
            const PAIRS: usize = 2048;
            let mut tree = int(1);
            for _ in 0..PAIRS {
                tree =
                    render_association(vec![(int(2), Expr::call(system_expr("List"), vec![tree]))]);
            }
            s.definitions.entry(owner).or_default().own_value = Some(tree);
            let ptr = own_args_ptr_key(&s, &owner);
            let path = vec![int(1); 2 * PAIRS];
            s.fail_next_positional_part_assignment_after_slot_replacement(owner);
            assert!(matches!(
                finish(&mut s, owner, path.clone(), 9),
                Err(EvalError::Cancelled)
            ));
            assert_eq!(own_args_ptr_key(&s, &owner), ptr);
            finish(&mut s, owner, path, 8).unwrap();
            // Consume the completed value one level at a time. Arbitrary deep
            // Expr drop is a separate native-stack concern.
            let mut node = s
                .definitions
                .get_mut(&owner)
                .unwrap()
                .own_value
                .take()
                .unwrap();
            for _ in 0..PAIRS {
                let Expr::Call { head, args } = node else {
                    panic!("lost association")
                };
                assert!(is_system_symbol_name(&head, "Association"));
                let (key, list) = flat_association_rule_parts(&args[0]).unwrap();
                assert_eq!(*key, int(2));
                let Expr::Call { head, args } = list else {
                    panic!("lost list")
                };
                assert!(is_system_symbol_name(head, "List"));
                node = args[0].clone();
            }
            assert_eq!(node, int(8));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn explicit_key_on_wide_owner_keeps_one_index_until_an_alias_needs_a_copy() {
    let mut s = session_with_test_control_builtins();
    let owner = install_association(&mut s, "wide", 1..=1024);
    seed_direct_write_proof(&mut s, &owner);
    let ptr = own_args_ptr_key(&s, &owner);
    let key = Expr::call(system_expr("Key"), vec![int(512)]);
    for i in 0..8 {
        finish(&mut s, owner, vec![key.clone()], i).unwrap();
        assert_eq!(own_args_ptr_key(&s, &owner), ptr);
        assert!(s.association_lvalue_has_valid_direct_proof(&owner));
        assert_eq!(s.association_lookup_work().index_builds, 1);
    }
    let alias = current_own_value(&s, &owner);
    finish(&mut s, owner, vec![key], 8).unwrap();
    assert_ne!(own_args_ptr_key(&s, &owner), ptr);
    let updated = current_own_value(&s, &owner);
    for _ in 0..2 {
        assert_eq!(
            s.apply_association_to_args(&alias, &[int(512)]),
            Some(int(7))
        );
        assert_eq!(
            s.apply_association_to_args(&updated, &[int(512)]),
            Some(int(8))
        );
    }
}

#[test]
fn explicit_key_append_obeys_the_index_retention_limit() {
    let mut s = session_with_test_control_builtins();
    let owner = install_association(&mut s, "edge", 1..=65_535);
    seed_direct_write_proof(&mut s, &owner);
    read_two_keys_to_build_the_index(&mut s, &owner);
    let ptr = own_args_ptr_key(&s, &owner);
    for (key, value, len) in [(0, 9, 65_536), (0, 10, 65_536), (-1, 11, 65_537)] {
        let selector = Expr::call(system_expr("Key"), vec![int(key)]);
        finish(&mut s, owner, vec![selector], value).unwrap();
        assert_eq!(own_args_ptr_key(&s, &owner), ptr);
        let current = current_own_value(&s, &owner);
        let Expr::Call { args, .. } = &current else {
            panic!("Part must preserve the association");
        };
        assert_eq!(args.len(), len);
        assert_eq!(
            s.apply_association_to_args(&current, &[int(key)]),
            Some(int(value))
        );
        assert_eq!(s.association_lookup_work().index_builds, 1);
    }
}
