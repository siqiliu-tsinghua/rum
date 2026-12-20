use super::*;

std::thread_local! {
    static KEY_INDICES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn copied_indices(count: usize) {
    KEY_INDICES.set(KEY_INDICES.get() + count);
}

fn deep_list(n: usize) -> Expr {
    let list = system_expr("List");
    let values = (1..=n).map(|i| Expr::small_integer(i as i64)).collect();
    let mut expr = Expr::call(list.clone(), values);
    for _ in 0..n {
        expr = Expr::call(list.clone(), vec![expr]);
    }
    expr
}

#[test]
fn completed_identity_reuses_deep_input_without_keys() {
    let mut session = Session::new();
    for n in [64, 32, 16, 8] {
        let expr = deep_list(n);
        KEY_INDICES.set(0);
        let result = flatten_level_groups(&mut session, &[], &expr, vec![vec![1]], None);
        assert_eq!(result, expr);
        assert_eq!(KEY_INDICES.get(), 0, "n = {n}");
        let (Expr::Call { args: a, .. }, Expr::Call { args: b, .. }) = (&expr, &result) else {
            panic!("expected calls");
        };
        assert!(SharedArgs::ptr_eq(a, b));
    }
}

#[test]
fn permuting_two_singleton_levels_stores_one_key_per_leaf() {
    let mut session = Session::new();
    for n in [64, 32, 16, 8] {
        let expr = deep_list(n);
        KEY_INDICES.set(0);
        // Level 2 comes first. Completion appends levels 1, 3, ..., n+1.
        let result = flatten_level_groups(&mut session, &[], &expr, vec![vec![2]], None);
        assert_eq!(result, expr);
        assert_eq!(KEY_INDICES.get(), n * (n + 1), "n = {n}");
    }
}

#[test]
fn pruning_a_late_empty_row_keeps_rebuilt_arguments_compact() {
    let list = system_expr("List");
    let row = Expr::call(list.clone(), (1..=4).map(Expr::small_integer).collect());
    let mut rows = Vec::with_capacity(130);
    rows.resize(128, row.clone());
    rows.push(Expr::call(list.clone(), Vec::new()));
    rows.push(row.clone());
    assert_eq!(rows.capacity(), 130);
    let input = Expr::call(list, rows);
    let output = flatten_level_groups(&mut Session::new(), &[], &input, vec![vec![1]], None);
    let Expr::Call { args, .. } = output else {
        panic!("expected a list");
    };
    assert_eq!(args.as_ref(), vec![row; 129]);
    assert_eq!(args.capacity(), args.len());
}

#[test]
fn transposed_short_rows_keep_compact_arguments() {
    let list = system_expr("List");
    let mut session = Session::new();
    for height in [2, 3] {
        let values = (1..=height).map(Expr::small_integer).collect::<Vec<_>>();
        let rows = values
            .iter()
            .map(|value| Expr::call(list.clone(), vec![value.clone(); 128]))
            .collect();
        let input = Expr::call(list.clone(), rows);
        let output = flatten_level_groups(&mut session, &[], &input, vec![vec![2]], None);
        let columns = list_items(&output).unwrap();
        assert_eq!(columns.len(), 128);
        for column in columns {
            let Expr::Call { args, .. } = column else {
                panic!("expected a list");
            };
            assert_eq!(args.as_ref(), values);
            assert_eq!(args.capacity(), args.len());
        }
    }
}

#[test]
fn identity_preserves_empty_frontier_values_and_prunes_only_missing_paths() {
    let mut session = Session::new();
    crate::install_core(&mut session);
    KEY_INDICES.set(0);
    for (call, expected) in [
        ("Flatten[{}, {{1}}]", "List[]"),
        ("Flatten[{a, {}, {b}}, {{1}}]", "List[a, List[], List[b]]"),
        (
            "Flatten[{{}, {a}, {}, {b, c}}, {}]",
            "List[List[a], List[b, c]]",
        ),
        (
            "Flatten[{{{}}, {{}}}, {{1}}]",
            "List[List[List[]], List[List[]]]",
        ),
        (
            "Flatten[{{{}, {a}, {}}, {{}}, {{b, c}}}, {{1}}]",
            "List[List[List[a]], List[List[b, c]]]",
        ),
        (
            "Flatten[f[f[], f[a], f[b, c]], {{1}}, f]",
            "f[f[a], f[b, c]]",
        ),
        ("Flatten[f[f[], f[a]], {}, g]", "f[f[], f[a]]"),
    ] {
        let outcome = session.eval_text(call).unwrap();
        assert!(outcome.messages.is_empty(), "{call}");
        assert_eq!(outcome.value.to_string(), expected, "{call}");
    }
    assert_eq!(KEY_INDICES.get(), 0);
}

#[test]
fn reordered_ragged_groups_use_lexicographic_keys_and_the_original_head() {
    let mut session = Session::new();
    crate::install_core(&mut session);
    for (call, expected) in [
        ("Flatten[{{{}}, {{}}}, {{2}}]", "List[]"),
        (
            "Flatten[{{{}, {a}}, {{b, c}, {}}}, {{2}, {3}}]",
            "List[List[List[b], List[c]], List[List[a]]]",
        ),
        (
            "Flatten[f[f[f[a,b],f[c]],f[f[d],f[e,f1]]],{{3,1}},f]",
            "f[f[a, c], f[d, e], f[b], f[f1]]",
        ),
    ] {
        let outcome = session.eval_text(call).unwrap();
        assert!(outcome.messages.is_empty(), "{call}");
        assert_eq!(outcome.value.to_string(), expected, "{call}");
    }
}

#[test]
fn identically_named_heads_keep_distinct_symbol_identities() {
    let generated = |id| {
        Expr::Atom(Atom::Symbol(rum_core::Symbol::with_identity(
            "Global`", "f", id,
        )))
    };
    let head = generated(1);
    let leaf = Expr::call(generated(2), vec![Expr::symbol("a")]);
    let row = Expr::call(head.clone(), vec![leaf.clone()]);
    let input = Expr::call(head.clone(), vec![row]);
    let output = flatten_level_groups(
        &mut Session::new(),
        &[],
        &input,
        vec![vec![2, 1]],
        Some(&head),
    );
    assert_eq!(output, Expr::call(head, vec![leaf]));
}

#[test]
fn level_validation_precedes_identity() {
    let mut session = Session::new();
    crate::install_core(&mut session);
    for (call, tag) in [
        ("Flatten[a, {{1}}]", "normal"),
        ("Flatten[{a}, {{}}]", "flpi"),
        ("Flatten[{a}, {{1}, {1}}]", "flrep"),
        ("Flatten[{a}, {{1}, {2}}]", "fldep"),
        ("Flatten[f[f[a]], {{1}}, g]", "fldep"),
    ] {
        let outcome = session.eval_text(call).unwrap();
        assert_eq!(outcome.messages.len(), 1, "{call}");
        assert_eq!(outcome.messages[0].symbol, "Flatten", "{call}");
        assert_eq!(outcome.messages[0].tag, tag, "{call}");
    }
}
