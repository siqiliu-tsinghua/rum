use super::*;

mod association_lvalue;
mod association_stability_tail;
mod byte_budget;

fn session_with_compound_expression() -> Session {
    crate::runtime::test_builtins::session_with_test_compound_expression_builtin()
}

fn call_parts(expr: &Expr) -> (&SharedExpr, &SharedArgs) {
    let Expr::Call { head, args } = expr else {
        panic!("expected a call expression");
    };
    (head, args)
}

fn cache_stable_call(session: &mut Session, expr: &Expr) -> StabilityBloom {
    let (stable, bloom) = session.cached_expr_stability_with_bloom(expr);
    assert!(stable);
    let (head, args) = call_parts(expr);
    assert!(
        session
            .call_stability_cache
            .contains_key(&CallStabilityCacheKey::new(head, args))
    );
    bloom
}

fn association_definition_cache_key(session: &Session, target: &Symbol) -> CallStabilityCacheKey {
    let current = session
        .definitions
        .get(target)
        .and_then(|definition| definition.own_value.as_ref())
        .expect("the test target must have an Association own value");
    let (head, args) = call_parts(current);
    assert!(is_system_symbol_name(head, "Association"));
    CallStabilityCacheKey::new(head, args)
}

fn association_definition_args_key(session: &Session, target: &Symbol) -> usize {
    let current = session
        .definitions
        .get(target)
        .and_then(|definition| definition.own_value.as_ref())
        .expect("the test target must have an Association own value");
    call_parts(current).1.ptr_key()
}

fn own_value_text(session: &Session, target: &Symbol) -> String {
    session
        .definitions
        .get(target)
        .and_then(|definition| definition.own_value.as_ref())
        .expect("the test target must have an own value")
        .to_string()
}

fn seed_association_stability_proof(session: &mut Session, target: &Symbol) {
    let current = session
        .definitions
        .get(target)
        .and_then(|definition| definition.own_value.clone())
        .expect("the test target must have an Association own value");
    assert!(session.cached_expr_is_evaluation_stable(&current));
    drop(current);
    let key = association_definition_cache_key(session, target);
    assert!(session.has_valid_call_stability_proof_for_key(key));
}

fn association_function_lvalue(target: Symbol, key: Expr) -> Expr {
    Expr::call(Expr::Atom(Atom::Symbol(target)), vec![key])
}

fn session_with_stable_association(name: &str) -> (Session, Symbol) {
    let mut session = Session::default();
    let target = Symbol::new(GLOBAL_CONTEXT, name);
    session.eval_text(&format!("{name} = <|x -> 1|>")).unwrap();
    seed_association_stability_proof(&mut session, &target);
    (session, target)
}

fn association_with_integer_keys(keys: impl IntoIterator<Item = i64>) -> Expr {
    Expr::call(
        system_expr("Association"),
        keys.into_iter()
            .map(|key| {
                Expr::call(
                    system_expr("Rule"),
                    vec![Expr::small_integer(key), Expr::small_integer(key)],
                )
            })
            .collect(),
    )
}

fn session_with_stable_identity_association(name: &str, identity: u64) -> (Session, Symbol) {
    let mut session = Session::default();
    let target = Symbol::with_identity(GLOBAL_CONTEXT, name, identity);
    session.definitions.entry(target).or_default().own_value =
        Some(association_with_integer_keys([1]));
    session.bump_evaluation_epoch_for_symbol(&target);
    seed_association_stability_proof(&mut session, &target);
    (session, target)
}

fn session_with_stable_identity_list(name: &str, identity: u64) -> (Session, Symbol) {
    let mut session = Session::default();
    let target = Symbol::with_identity(GLOBAL_CONTEXT, name, identity);
    session.definitions.entry(target).or_default().own_value =
        Some(Expr::call(system_expr("List"), Vec::new()));
    session.bump_evaluation_epoch_for_symbol(&target);

    let current = session
        .definitions
        .get(&target)
        .and_then(|definition| definition.own_value.clone())
        .expect("the identity target must have a List own value");
    assert!(session.cached_expr_is_evaluation_stable(&current));
    drop(current);
    (session, target)
}

#[test]
fn association_stability_index_preserves_distinct_and_duplicate_verdicts() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let indexed_len = ASSOCIATION_INDEX_THRESHOLD as i64 + 1;
    let distinct = association_with_integer_keys(0..indexed_len);
    assert!(session.cached_expr_is_evaluation_stable(&distinct));

    let duplicate = association_with_integer_keys((0..indexed_len).chain([0]));
    assert!(!session.cached_expr_is_evaluation_stable(&duplicate));
}

#[test]
fn plain_atom_list_stability_caches_its_proof_and_rejects_effectful_entries() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let list = Expr::call(
        system_expr("List"),
        (0..600).map(Expr::small_integer).collect(),
    );
    cache_stable_call(&mut session, &list);

    let with_nothing = Expr::call(
        system_expr("List"),
        vec![
            Expr::small_integer(1),
            system_expr("Nothing"),
            Expr::small_integer(2),
        ],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&with_nothing));

    let with_call = Expr::call(
        system_expr("List"),
        vec![
            Expr::small_integer(1),
            Expr::call(
                system_expr("Plus"),
                vec![Expr::small_integer(1), Expr::small_integer(2)],
            ),
        ],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&with_call));
}

fn derivative_factor(symbol: Symbol, variable: Symbol, depth: usize) -> Expr {
    let operator = Expr::call(
        Expr::call(system_expr("Derivative"), vec![Expr::small_integer(1)]),
        vec![Expr::Atom(Atom::Symbol(symbol))],
    );
    let mut argument = Expr::Atom(Atom::Symbol(variable));
    for _ in 0..depth {
        argument = Expr::call(Expr::Atom(Atom::Symbol(symbol)), vec![argument]);
    }
    Expr::call(operator, vec![argument])
}

fn derivative_product(symbol: Symbol, variable: Symbol, count: usize) -> Expr {
    Expr::call(
        system_expr("Times"),
        (0..count)
            .map(|depth| derivative_factor(symbol, variable, depth))
            .collect(),
    )
}

#[test]
fn canonical_derivative_product_is_stable_and_rechecks_symbol_writes() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let sin = Symbol::from_name("Sin");
    let variable = Symbol::from_name("x");
    let product = derivative_product(sin, variable, 8);
    cache_stable_call(&mut session, &product);
    let evaluated = session.eval_text(&product.to_string()).unwrap().value;
    assert_eq!(evaluated, product);
    let Expr::Call { args, .. } = &product else {
        panic!("expected Times product");
    };
    for factor in args.iter() {
        assert!(session.cached_expr_is_evaluation_stable(factor));
    }

    let definition = session.definitions.entry(variable).or_default();
    definition.own_value = Some(Expr::small_integer(7));
    session.bump_evaluation_epoch_for_symbol(&variable);
    assert!(!session.cached_expr_is_evaluation_stable(&product));
    assert!(!session.cached_expr_is_evaluation_stable(&derivative_product(sin, variable, 8)));

    let mut derivative_session = Session::default();
    let derivative = Symbol::system("Derivative");
    let cached_product = derivative_product(sin, variable, 8);
    cache_stable_call(&mut derivative_session, &cached_product);
    derivative_session
        .definitions
        .entry(derivative)
        .or_default()
        .own_value = Some(Expr::small_integer(7));
    derivative_session.bump_evaluation_epoch_for_symbol(&derivative);
    assert!(!derivative_session.cached_expr_is_evaluation_stable(&cached_product));

    let mut subvalue_session = Session::default();
    let subvalue_product = derivative_product(sin, variable, 8);
    cache_stable_call(&mut subvalue_session, &subvalue_product);
    let subvalue_lhs = Expr::call(
        Expr::call(system_expr("Derivative"), vec![Expr::small_integer(1)]),
        vec![Expr::Atom(Atom::Symbol(sin))],
    );
    let mut definition = SymbolDefinition::default();
    definition.sub_values.push(SubValue {
        lhs: subvalue_lhs.clone(),
        rhs: Expr::small_integer(99),
        delayed: false,
        rhs_may_splice_without_bindings: false,
        matcher: MatcherNode::Exact(subvalue_lhs),
        matcher_attribute_revision: 0,
        guards: Box::new([]),
    });
    subvalue_session.definitions.insert(derivative, definition);
    subvalue_session.bump_evaluation_epoch_for_symbol(&derivative);
    assert!(!subvalue_session.cached_expr_is_evaluation_stable(&subvalue_product));
}

#[test]
fn symbolic_product_stability_rejects_reducible_or_unordered_factors() {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let mut session = Session::default();
    let sin = Symbol::from_name("Sin");
    let variable = Symbol::from_name("x");
    let first = derivative_factor(sin, variable, 0);
    let second = derivative_factor(sin, variable, 1);
    let third = derivative_factor(sin, variable, 2);

    let ordered = Expr::call(
        system_expr("Times"),
        vec![first.clone(), second.clone(), third.clone()],
    );
    cache_stable_call(&mut session, &ordered);

    let unordered = Expr::call(
        system_expr("Times"),
        vec![second.clone(), first.clone(), third.clone()],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&unordered));

    let duplicate = Expr::call(
        system_expr("Times"),
        vec![first.clone(), second.clone(), second.clone()],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&duplicate));

    let numeric = Expr::call(
        system_expr("Times"),
        vec![Expr::small_integer(2), first.clone(), second.clone()],
    );
    assert!(!session.cached_expr_is_evaluation_stable(&numeric));

    let power = Expr::call(
        system_expr("Power"),
        vec![Expr::Atom(Atom::Symbol(variable)), Expr::small_integer(2)],
    );
    let with_power = Expr::call(system_expr("Times"), vec![power, first.clone()]);
    assert!(!session.cached_expr_is_evaluation_stable(&with_power));

    let times = Symbol::system("Times");
    let mut changed_attributes = crate::runtime::default_system_attribute_set(&times);
    changed_attributes.remove(Attribute::Orderless);
    session.set_attribute_set_for_symbol(times, changed_attributes);
    assert!(!session.cached_expr_is_evaluation_stable(&ordered));

    let mut definition_session = Session::default();
    let mut definition = SymbolDefinition::default();
    definition.own_value = Some(Expr::small_integer(0));
    definition_session.definitions.insert(times, definition);
    definition_session.bump_evaluation_epoch();
    assert!(!definition_session.cached_expr_is_evaluation_stable(&ordered));
}

#[test]
fn append_to_args_become_exclusive_after_definition_take_and_cache_entry_removal() {
    let mut semantic_session = Session::default();
    semantic_session.eval_text("lst = {}").unwrap();
    semantic_session.eval_text("AppendTo[lst, 1]").unwrap();
    assert_eq!(
        own_value_text(&semantic_session, &Symbol::new(GLOBAL_CONTEXT, "lst")),
        "List[1]"
    );

    // The identity-bearing target is dirty only in the generated lane, while
    // the List proof depends only on the regular lane.
    let (mut session, target) = session_with_stable_identity_list("generatedAppendTarget", 2);
    let updated = session
        .try_incremental_append_to_plain_list(
            &Expr::Atom(Atom::Symbol(target)),
            &Expr::small_integer(1),
        )
        .unwrap()
        .expect("the identity target must accept the incremental append");
    assert_eq!(updated.to_string(), "List[1]");
    drop(updated);

    let mut current = session
        .definitions
        .get_mut(&target)
        .and_then(|definition| definition.own_value.take())
        .expect("AppendTo must leave its updated List in the definition");
    let Expr::Call { head, args } = &mut current else {
        panic!("AppendTo must store a call expression");
    };
    let key = CallStabilityCacheKey::new(head, args);

    assert!(
        args.get_mut().is_none(),
        "the exact call-stability entry must initially retain the SharedArgs"
    );
    let proof = session
        .take_call_stability_proof(head, args)
        .expect("the incremental AppendTo result must have an exact call-stability entry");
    assert!(!session.call_stability_cache.contains_key(&key));
    assert_ne!(proof.bloom, StabilityBloom::default());

    assert!(
        args.get_mut().is_some(),
        "cache-entry removal plus definition take must leave exactly one strong SharedArgs owner"
    );
}

#[test]
fn shared_args_make_mut_profiles_only_cow_and_preserves_alias_values() {
    let profiling_enabled = rum_core::repr_profile_enabled();

    let mut unique = SharedArgs::new(vec![Expr::small_integer(1)]);
    let unique_key = unique.ptr_key();
    let before_unique_mutation = rum_core::repr_profile_snapshot();
    assert!(unique.get_mut().is_some());
    unique.make_mut().push(Expr::small_integer(2));
    let after_unique_mutation = rum_core::repr_profile_snapshot();
    assert_eq!(unique.ptr_key(), unique_key);
    assert_eq!(
        after_unique_mutation.shared_args_alloc,
        before_unique_mutation.shared_args_alloc
    );

    let mut aliased = SharedArgs::new(vec![Expr::small_integer(3)]);
    let alias = aliased.clone();
    let alias_key = alias.ptr_key();
    let before_cow = rum_core::repr_profile_snapshot();
    assert!(aliased.get_mut().is_none());
    aliased.make_mut().push(Expr::small_integer(4));
    let after_cow = rum_core::repr_profile_snapshot();

    assert_ne!(aliased.ptr_key(), alias_key);
    assert_eq!(alias.as_ref(), &[Expr::small_integer(3)]);
    assert_eq!(
        aliased.as_ref(),
        &[Expr::small_integer(3), Expr::small_integer(4)]
    );
    assert_eq!(
        after_cow.shared_args_alloc - before_cow.shared_args_alloc,
        u64::from(profiling_enabled)
    );
}

#[test]
fn removing_valid_call_stability_entry_preserves_evaluation_outcome() {
    let mut session = session_with_compound_expression();
    session.eval_text("stableExpr = h[1, 2]").unwrap();
    session.clear_evaluation_caches();
    session.eval_text("stableExpr").unwrap();
    let with_entry = session.eval_text("stableExpr").unwrap();
    let (head, args) = call_parts(&with_entry.value);

    assert!(session.take_call_stability_proof(head, args).is_some());
    let without_entry = session.eval_text("stableExpr").unwrap();

    assert_eq!(without_entry, with_entry);
}

#[test]
fn generation_stale_pointer_matched_entry_is_evicted_without_proof() {
    let mut session = Session::default();
    let expr = Expr::call(system_expr("List"), vec![Expr::small_integer(1)]);
    cache_stable_call(&mut session, &expr);
    let (head, args) = call_parts(&expr);
    let key = CallStabilityCacheKey::new(head, args);
    session.call_stability_generation += 1;

    assert!(session.take_call_stability_proof(head, args).is_none());
    assert!(!session.call_stability_cache.contains_key(&key));
}

#[test]
fn dirty_pointer_matched_entry_is_evicted_without_proof() {
    let mut session = Session::default();
    let observed = Symbol::new(GLOBAL_CONTEXT, "observed");
    let expr = Expr::call(
        Expr::Atom(Atom::Symbol(observed)),
        vec![Expr::small_integer(1)],
    );
    cache_stable_call(&mut session, &expr);
    let (head, args) = call_parts(&expr);
    let key = CallStabilityCacheKey::new(head, args);
    session.bump_evaluation_epoch_for_symbol(&observed);

    assert!(session.take_call_stability_proof(head, args).is_none());
    assert!(!session.call_stability_cache.contains_key(&key));
}

#[test]
fn pointer_mismatched_entry_is_left_untouched() {
    let mut session = Session::default();
    let requested = Expr::call(system_expr("List"), vec![Expr::small_integer(1)]);
    let mismatched = Expr::call(system_expr("List"), vec![Expr::small_integer(2)]);
    let (requested_head, requested_args) = call_parts(&requested);
    let (mismatched_head, mismatched_args) = call_parts(&mismatched);
    let key = CallStabilityCacheKey::new(requested_head, requested_args);
    session.call_stability_cache.insert(
        key,
        CallStabilityCacheEntry {
            payload_bytes: session
                .call_stability_cache
                .payload_bytes(mismatched_head, mismatched_args) as u32,
            generation: session.call_stability_generation,
            head: mismatched_head.clone(),
            args: mismatched_args.clone(),
            stable: true,
            bloom: StabilityBloom::default(),
            dirty_snapshot: session.stability_dirty_bloom,
        },
    );

    assert!(
        session
            .take_call_stability_proof(requested_head, requested_args)
            .is_none()
    );
    assert!(session.take_call_stability_proof_for_key(key).is_none());
    let remaining = session
        .call_stability_cache
        .get(&key)
        .expect("a pointer mismatch must leave the cache entry untouched");
    assert!(SharedExpr::ptr_eq(&remaining.head, mismatched_head));
    assert!(SharedArgs::ptr_eq(&remaining.args, mismatched_args));
}

#[test]
fn valid_call_stability_proof_preflight_is_non_consuming_and_reuses_validity() {
    let mut session = Session::default();
    let expr = Expr::call(system_expr("List"), vec![Expr::small_integer(1)]);
    cache_stable_call(&mut session, &expr);
    let (head, args) = call_parts(&expr);
    let key = CallStabilityCacheKey::new(head, args);

    assert!(session.has_valid_call_stability_proof_for_key(key));
    assert!(session.call_stability_cache.contains_key(&key));

    session.call_stability_generation += 1;
    assert!(!session.has_valid_call_stability_proof_for_key(key));
    assert!(
        session.call_stability_cache.contains_key(&key),
        "preflight must not remove a stale entry"
    );
}

#[test]
fn proof_reinsertion_uses_current_generation_dirty_snapshot_and_bloom() {
    let mut session = Session::default();
    let expr = Expr::call(system_expr("List"), vec![Expr::small_integer(1)]);
    cache_stable_call(&mut session, &expr);
    let (head, args) = call_parts(&expr);
    let mut proof = session
        .take_call_stability_proof(head, args)
        .expect("the stable List must yield a proof");

    let newly_dirty = Symbol::new(GLOBAL_CONTEXT, "newlyDirty");
    session.bump_evaluation_epoch_for_symbol(&newly_dirty);
    session.call_stability_generation += 1;
    proof.bloom.union_assign(StabilityBloom::regular(
        super::stability::symbol_stability_bloom_bit(&newly_dirty),
    ));
    let expected_bloom = proof.bloom;
    let current_generation = session.call_stability_generation;
    let current_dirty_snapshot = session.stability_dirty_bloom;

    session.reinsert_call_stability_proof(head.clone(), args.clone(), proof);

    let entry = session
        .call_stability_cache
        .get(&CallStabilityCacheKey::new(head, args))
        .expect("reinsertion must seed the exact entry");
    assert_eq!(entry.generation, current_generation);
    assert_eq!(entry.dirty_snapshot, current_dirty_snapshot);
    assert_eq!(entry.bloom, expected_bloom);
    assert!(entry.stable);
    let (stable, hit_bloom) = session.cached_expr_stability_with_bloom(&expr);
    assert!(stable);
    assert_eq!(hit_bloom, expected_bloom);
}

#[test]
fn path_eviction_removes_only_the_named_exact_call_nodes() {
    let mut session = Session::default();
    let leaf = Expr::call(Expr::symbol("leafHead"), vec![Expr::small_integer(1)]);
    let middle = Expr::call(Expr::symbol("middleHead"), vec![leaf]);
    let nested = Expr::call(Expr::symbol("outerHead"), vec![middle]);
    let unrelated = Expr::call(Expr::symbol("unrelatedHead"), vec![Expr::small_integer(2)]);
    cache_stable_call(&mut session, &nested);
    cache_stable_call(&mut session, &unrelated);

    let (outer_head, outer_args) = call_parts(&nested);
    let (middle_head, middle_args) = call_parts(&outer_args[0]);
    let (leaf_head, leaf_args) = call_parts(&middle_args[0]);
    let (unrelated_head, unrelated_args) = call_parts(&unrelated);
    let outer_key = CallStabilityCacheKey::new(outer_head, outer_args);
    let middle_key = CallStabilityCacheKey::new(middle_head, middle_args);
    let leaf_key = CallStabilityCacheKey::new(leaf_head, leaf_args);
    let unrelated_key = CallStabilityCacheKey::new(unrelated_head, unrelated_args);

    session.evict_call_stability_path(&[(outer_head, outer_args), (middle_head, middle_args)]);

    assert!(!session.call_stability_cache.contains_key(&outer_key));
    assert!(!session.call_stability_cache.contains_key(&middle_key));
    assert!(session.call_stability_cache.contains_key(&leaf_key));
    assert!(session.call_stability_cache.contains_key(&unrelated_key));

    cache_stable_call(&mut session, &nested);
    session.evict_call_stability_keys(&[outer_key, middle_key]);

    assert!(!session.call_stability_cache.contains_key(&outer_key));
    assert!(!session.call_stability_cache.contains_key(&middle_key));
    assert!(session.call_stability_cache.contains_key(&leaf_key));
    assert!(session.call_stability_cache.contains_key(&unrelated_key));
}

#[test]
fn append_to_preserves_an_aliased_list_value() {
    let mut session = session_with_compound_expression();
    let outcome = session
        .eval_text("x = {1, 2}; y = x; AppendTo[y, 3]; {x, y}")
        .unwrap();

    assert_eq!(outcome.value.to_string(), "List[List[1, 2], List[1, 2, 3]]");
    assert!(outcome.messages.is_empty());
}

#[test]
fn evaluation_cache_is_invalidated_by_new_down_value() {
    let mut session = Session::default();

    assert_eq!(session.eval_text("f[1]").unwrap().value.to_string(), "f[1]");
    assert!(!session.symbol_call_effect_cache.is_empty());

    session.eval_text("f[x_] := x + 1").unwrap();

    assert_eq!(session.eval_text("f[1]").unwrap().value.to_string(), "2");
}

#[test]
fn evaluation_cache_is_invalidated_by_attribute_change() {
    let mut session = Session::default();

    assert_eq!(
        session.eval_text("f[{a, b}]").unwrap().value.to_string(),
        "f[List[a, b]]"
    );
    assert!(!session.symbol_call_effect_cache.is_empty());

    session.eval_text("SetAttributes[f, Listable]").unwrap();

    assert_eq!(
        session.eval_text("f[{a, b}]").unwrap().value.to_string(),
        "List[f[a], f[b]]"
    );
}

#[test]
fn repeated_writes_to_one_symbol_keep_invalidation_sound() {
    let mut session = session_with_compound_expression();

    session.eval_text("g[] := (s = s + 1; s)").unwrap();
    session.eval_text("s = 0").unwrap();
    assert_eq!(session.eval_text("g[]").unwrap().value.to_string(), "1");
    assert_eq!(session.eval_text("g[]").unwrap().value.to_string(), "2");
    assert_eq!(session.eval_text("s").unwrap().value.to_string(), "2");
}

#[test]
fn stability_cache_survives_unrelated_symbol_writes() {
    let mut session = Session::default();

    // Populate the call-stability cache with a stable expression.
    assert_eq!(
        session.eval_text("h[1, 2]").unwrap().value.to_string(),
        "h[1, 2]"
    );

    // Writing an unrelated symbol must not change the stable verdict...
    session.eval_text("unrelated = 5").unwrap();
    assert_eq!(
        session.eval_text("h[1, 2]").unwrap().value.to_string(),
        "h[1, 2]"
    );

    // ...while a write to the observed head must flip it.
    session.eval_text("h[x_, y_] := x + y").unwrap();
    assert_eq!(session.eval_text("h[1, 2]").unwrap().value.to_string(), "3");
}

#[test]
fn repeated_unrelated_writes_do_not_bump_call_stability_generation() {
    let mut session = Session::default();

    session.eval_text("stableExpr = h[1, 2, 3]").unwrap();
    session.clear_evaluation_caches();
    assert_eq!(
        session.eval_text("stableExpr").unwrap().value.to_string(),
        "h[1, 2, 3]"
    );
    assert!(!session.call_stability_cache.is_empty());

    let generation = session.call_stability_generation;
    session.eval_text("unrelatedWrite = 1").unwrap();
    session.eval_text("unrelatedWrite = 2").unwrap();
    session.eval_text("unrelatedWrite = 3").unwrap();

    assert_eq!(session.call_stability_generation, generation);
    assert_eq!(
        session.eval_text("stableExpr").unwrap().value.to_string(),
        "h[1, 2, 3]"
    );
}

#[test]
fn stability_native_stack_poll_is_strided_and_fails_closed() {
    let mut session = Session::empty();
    session.resource_limits.native_stack_limit = 0;
    let ordinary_miss = Expr::call(system_expr("List"), vec![Expr::small_integer(1)]);

    crate::runtime::native_stack_guard::with_thread_native_stack_base(usize::MAX, || {
        session.stability_native_stack_poll_counter = 0;
        assert_eq!(
            session.cached_expr_stability_with_bloom(&Expr::small_integer(1)),
            (true, StabilityBloom::default()),
            "an atom stability check must keep its ordinary verdict"
        );
        assert_eq!(session.stability_native_stack_poll_counter, 0);
        let ordinary_verdict = session.cached_expr_stability_with_bloom(&ordinary_miss);
        assert!(
            ordinary_verdict.0,
            "a non-polling call-cache miss must keep its ordinary verdict"
        );
        assert_eq!(session.stability_native_stack_poll_counter, 1);
        assert_eq!(
            session.cached_expr_stability_with_bloom(&ordinary_miss),
            ordinary_verdict,
            "a call-cache hit must keep its ordinary verdict"
        );
        assert_eq!(session.stability_native_stack_poll_counter, 1);

        session.stability_native_stack_poll_counter = u64::MAX;
        assert_eq!(
            session.cached_expr_stability_with_bloom(&Expr::call(
                system_expr("List"),
                vec![Expr::small_integer(2)],
            )),
            (false, StabilityBloom::default()),
            "a polling call-cache miss must fail closed when the byte budget is exhausted"
        );
        assert_eq!(session.stability_native_stack_poll_counter, 0);
    });
}

const CALL_STABILITY_PROFILE_GATE_CHILD_ENV: &str = "RUM_CALL_STABILITY_PROFILE_GATE_CHILD";

#[test]
#[ignore = "release-only profiling gate; run with RUM_PROFILE_EVALUATION_CACHE=1"]
fn call_stability_profile_reports_per_source_head_outcomes() {
    assert!(
        std::env::var_os("RUM_PROFILE_EVALUATION_CACHE")
            .is_some_and(|value| !value.is_empty() && value != "0"),
        "this profiling gate must be run with RUM_PROFILE_EVALUATION_CACHE=1"
    );

    if std::env::var_os(CALL_STABILITY_PROFILE_GATE_CHILD_ENV).is_some() {
        let mut session = Session::default();
        session
            .eval_text("profileGate[] := profileLeaf[1]")
            .unwrap();
        reset_evaluation_cache_profile_counters();

        let outcome = session.eval_script("profileGate[]\nprofileGate[]").unwrap();
        assert_eq!(outcome.value.to_string(), "profileLeaf[1]");
        print_evaluation_cache_profile_snapshot("call-stability-profile-gate");
        return;
    }

    let current_exe = std::env::current_exe().unwrap();
    let test_name = format!(
        "{}::call_stability_profile_reports_per_source_head_outcomes",
        module_path!()
            .strip_prefix("rum_runtime::")
            .unwrap_or(module_path!())
    );
    let output = std::process::Command::new(current_exe)
        .arg("--exact")
        .arg(test_name)
        .arg("--ignored")
        .arg("--nocapture")
        .arg("--test-threads=1")
        .env(CALL_STABILITY_PROFILE_GATE_CHILD_ENV, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "profiling gate child failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8(output.stderr).unwrap();
    let rows = stderr
        .lines()
        .filter(|line| line.starts_with("rum-profile evaluation-cache call-stability-source-head "))
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        [
            "rum-profile evaluation-cache call-stability-source-head rank=1 source=profileGate head=profileLeaf checks=2 hits=1 misses=1 miss_absent=1 miss_generation=0 miss_dirty=0 miss_pointer=0 insertions=1 rewritten_dirty_skips=0"
        ],
        "the profiling gate must retain its per-source/head outcome row\nchild stderr:\n{stderr}"
    );
    eprintln!("{}", rows[0]);
}

#[test]
fn generated_dollar_name_requires_a_trailing_digit_suffix() {
    for (name, expected) in [
        ("x$1", true),
        ("x$1$2", true),
        ("x$", false),
        ("x$1a", false),
        ("x$abc", false),
        ("x", false),
        ("$1", true),
        ("1", false),
    ] {
        let symbol = Symbol::new("Global`", name);
        assert_eq!(
            symbol_has_generated_dollar_name(&symbol),
            expected,
            "{name}"
        );
    }
}
