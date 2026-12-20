use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{Atom, Expr, GLOBAL_CONTEXT, SharedArgs, SharedExpr, Symbol};

thread_local! {
    static VISITS: Cell<usize> = const { Cell::new(0) };
    static LAST_PAIR_COUNT: Cell<usize> = const { Cell::new(0) };
    static WORKLISTS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn visit() {
    VISITS.set(VISITS.get() + 1);
}

pub(super) fn completed(pairs: usize) {
    LAST_PAIR_COUNT.set(pairs);
}

pub(super) fn worklist() {
    WORKLISTS.set(WORKLISTS.get() + 1);
}

// Count actual worklist construction, including walks that memoize no pairs.
fn comparison<T: PartialEq>(lhs: &T, rhs: &T) -> (bool, usize, usize) {
    VISITS.set(0);
    WORKLISTS.set(0);
    (lhs == rhs, VISITS.get(), WORKLISTS.get())
}

fn equal_visits<T: PartialEq>(lhs: &T, rhs: &T) -> usize {
    VISITS.set(0);
    assert!(lhs == rhs);
    VISITS.get()
}

fn dag(depth: usize) -> Expr {
    (0..depth).fold(Expr::small_integer(1), |x, _| {
        Expr::call(Expr::symbol("f"), vec![x.clone(), x])
    })
}

fn tree(depth: usize) -> Expr {
    if depth == 0 {
        return Expr::small_integer(1);
    }
    Expr::call(Expr::symbol("f"), vec![tree(depth - 1), tree(depth - 1)])
}

fn args(expr: &Expr) -> &SharedArgs {
    let Expr::Call { args, .. } = expr else {
        panic!("expected a call");
    };
    args
}

fn hash(value: &impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    value.hash(&mut state);
    state.finish()
}

#[test]
fn independent_dags_visit_two_argument_slots_per_level() {
    // Calibrate the counter on a full tree. The root head is compared
    // directly, then the walk sees every other occurrence.
    assert_eq!(equal_visits(&tree(4), &tree(4)), 30);
    for depth in [1, 2, 8, 12, 16] {
        let a = dag(depth);
        let b = dag(depth);
        assert!(!SharedArgs::ptr_eq(args(&a), args(&b)));
        assert_eq!(equal_visits(&a, &b), 2 * depth);
        assert_eq!(equal_visits(args(&a), args(&b)), 2 * depth);
        assert_eq!(equal_visits(&a, &a.clone()), 0);
        assert_eq!(equal_visits(args(&a), &args(&a).clone()), 0);

        let a = SharedExpr::new(a);
        let b = SharedExpr::new(b);
        assert_eq!(equal_visits(&a, &b), 2 * depth);
        assert_eq!(equal_visits(&a, &a.clone()), 0);
    }
}

#[test]
fn compound_heads_and_arguments_share_one_walk() {
    let make = || (0..16).fold(Expr::symbol("x"), |x, _| Expr::call(x.clone(), vec![x]));
    let visits = equal_visits(&make(), &make());
    assert!((1..=33).contains(&visits), "{visits} visits");
}

#[test]
fn sharing_can_start_at_different_levels_on_the_two_sides() {
    // On the left the unary wrapper is shared. On the right two distinct
    // wrappers share their child. No corresponding edges are both shared.
    let wrap = |x| Expr::call(Expr::symbol("g"), vec![x]);
    let left = (0..16).fold(Expr::small_integer(1), |x, _| {
        let y = wrap(x);
        Expr::call(Expr::symbol("f"), vec![y.clone(), y])
    });
    let right = (0..16).fold(Expr::small_integer(1), |x, _| {
        Expr::call(Expr::symbol("f"), vec![wrap(x.clone()), wrap(x)])
    });
    assert_eq!(equal_visits(&left, &right), 4 * 16);
    assert_eq!(equal_visits(&right, &left), 4 * 16);
}

#[test]
fn either_half_of_a_call_can_be_shared_across_distinct_siblings() {
    // The head's children have only one owner. Only memoizing the head
    // pair avoids walking those children for every different outer call.
    let calls = || {
        let head = SharedExpr::new(tree(4));
        SharedArgs::new(
            (0..64)
                .map(|i| Expr::call_shared(head.clone(), vec![Expr::small_integer(i)].into()))
                .collect(),
        )
    };
    assert_eq!(equal_visits(&calls(), &calls()), 64 + 64 + 31);

    let calls = || {
        let args = SharedArgs::new(vec![tree(4)]);
        SharedArgs::new(
            (0..64)
                .map(|i| Expr::call_with_shared_args(Expr::small_integer(i), args.clone()))
                .collect(),
        )
    };
    assert_eq!(equal_visits(&calls(), &calls()), 64 + 31);
}

#[test]
fn sharing_and_expansion_are_invisible_to_equality_and_hashing() {
    let a = dag(8);
    let b = tree(8);
    let siblings_share_args = |expr| {
        let children = args(expr);
        SharedArgs::ptr_eq(args(&children[0]), args(&children[1]))
    };
    assert!(siblings_share_args(&a));
    assert!(!siblings_share_args(&b));
    assert!(a == dag(8));
    assert!(LAST_PAIR_COUNT.get() > 0);
    assert!(a == b);
    assert_eq!(LAST_PAIR_COUNT.get(), 0);
    assert!(b == a);
    assert_eq!(LAST_PAIR_COUNT.get(), 0);
    assert_eq!(hash(&a), hash(&b));
    assert_eq!(args(&a), args(&b));
    assert_eq!(hash(args(&a)), hash(args(&b)));
    let a = SharedExpr::new(a);
    let b = SharedExpr::new(b);
    assert_eq!(a, b);
    assert_eq!(hash(&a), hash(&b));
}

#[test]
fn a_late_difference_survives_repeated_pairs_and_copy_on_write() {
    let a = dag(12);
    let mut b = dag(12);
    let original = b.clone();
    assert!(a == b);
    let before = hash(&b);
    let mut last = &mut b;
    while let Expr::Call { args, .. } = last {
        last = &mut args.make_mut()[1];
    }
    *last = Expr::small_integer(2);
    assert!(a != b && b != a);
    assert!(args(&a) != args(&b));
    assert!(a == original);
    assert_eq!(hash(&original), before);

    let mut expanded = tree(12);
    assert_eq!(hash(&expanded), before);
    let mut last = &mut expanded;
    while let Expr::Call { args, .. } = last {
        last = &mut args.get_mut().unwrap()[1];
    }
    *last = Expr::small_integer(2);
    assert!(expanded == b);
    assert_eq!(hash(&expanded), hash(&b));
}

#[test]
fn head_and_argument_pairs_are_independent() {
    let symbol = |id| Expr::Atom(Atom::Symbol(Symbol::with_identity(GLOBAL_CONTEXT, "f", id)));
    let repeated = Expr::call(symbol(1), vec![dag(5)]);
    let lhs = SharedArgs::new(vec![repeated.clone(), repeated]);
    let first = Expr::call(symbol(1), vec![dag(5)]);
    let Expr::Call { head, args } = &first else {
        panic!("expected a call");
    };
    for last in [
        Expr::call_with_shared_args(symbol(2), args.clone()),
        Expr::call_with_shared_args(dag(1), args.clone()),
        Expr::call_shared(head.clone(), SharedArgs::default()),
        Expr::call_shared(head.clone(), vec![Expr::small_integer(1)].into()),
    ] {
        let rhs = SharedArgs::new(vec![first.clone(), last]);
        assert!(lhs != rhs && rhs != lhs);
    }
}

#[test]
fn small_trees_and_one_sided_expansions_skip_the_worklist() {
    // Calibrate on a shared graph and on its same-root alias.
    let shared = dag(18);
    assert_eq!(comparison(&shared, &dag(18)), (true, 36, 1));
    assert_eq!(comparison(&shared, &shared.clone()), (true, 0, 0));

    let tiny = || {
        Expr::call(
            Expr::symbol("f"),
            vec![Expr::call(Expr::symbol("g"), vec![Expr::small_integer(1)])],
        )
    };
    assert_eq!(comparison(&tiny(), &tiny()), (true, 2, 0));
    assert_eq!(comparison(&tree(6), &tree(6)), (true, 126, 0));
    let compound = || Expr::call(tree(2), vec![tree(2)]);
    assert_eq!(comparison(&compound(), &compound()), (true, 15, 0));

    let (a, b) = (dag(8), tree(8));
    assert_eq!(comparison(&a, &b), (true, 510, 0));
    assert_eq!(comparison(&b, &a), (true, 510, 0));
    assert_eq!(comparison(args(&a), args(&b)), (true, 510, 0));
}

#[test]
fn external_owners_of_a_unary_chain_do_not_force_a_worklist() {
    for compound in [false, true] {
        let mut keep = Vec::new();
        let mut make = || {
            (0..64).fold(Expr::small_integer(1), |child, _| {
                keep.push(child.clone());
                if compound {
                    Expr::call(child, vec![Expr::small_integer(0)])
                } else {
                    Expr::call(Expr::symbol("g"), vec![child])
                }
            })
        };
        let (same, _, walks) = comparison(&make(), &make());
        assert!(same);
        assert_eq!(walks, 0);
    }
}

#[test]
fn externally_owned_flat_calls_keep_the_mixed_list_on_the_short_path() {
    let mut keep = Vec::new();
    let mut make = |four| {
        let children = vec![
            Expr::small_integer(1),
            Expr::small_integer(2),
            Expr::call(
                Expr::symbol("List"),
                vec![Expr::small_integer(3), Expr::small_integer(four)],
            ),
            Expr::call(Expr::symbol("g"), vec![Expr::small_integer(5)]),
        ];
        // Hold the same outside references that a stored value can retain.
        keep.extend(children.iter().cloned());
        Expr::call(Expr::symbol("f"), children)
    };
    let a = make(4);
    assert_eq!(comparison(&a, &make(4)), (true, 7, 0));
    let (same, _, walks) = comparison(&a, &make(6));
    assert!(!same);
    assert_eq!(walks, 0);
}

#[test]
fn branching_depth_switches_to_one_walk_even_without_sharing() {
    let make = |depth| {
        (0..depth).fold(Expr::small_integer(1), |child, _| {
            Expr::call(Expr::symbol("g"), vec![child, Expr::small_integer(2)])
        })
    };
    // The root head is handled before entering the bounded tree walk.
    let n = super::TREE_DEPTH + 1;
    assert_eq!(comparison(&make(n), &make(n)), (true, 2 * n, 0));
    let n = n + 1;
    assert_eq!(comparison(&make(n), &make(n)), (true, 2 * n, 1));
    assert_eq!(LAST_PAIR_COUNT.get(), 0);
    // Even when depth forces fallback, sharing on just one side should
    // allocate no pair entries.
    let (a, b) = (make(n), make(n));
    let _owner = args(&a)[0].clone();
    for (lhs, rhs) in [(&a, &b), (&b, &a)] {
        assert_eq!(comparison(lhs, rhs), (true, 2 * n, 1));
        assert_eq!(LAST_PAIR_COUNT.get(), 0);
    }
}

#[test]
fn a_shared_suffix_after_a_tree_prefix_preserves_a_late_mismatch() {
    let make = |last| SharedArgs::new(vec![tree(2), dag(18), Expr::small_integer(last)]);
    let (a, b) = (make(1), make(2));
    for (lhs, rhs) in [(&a, &b), (&b, &a)] {
        let (same, visits, walks) = comparison(lhs, rhs);
        assert!(!same);
        assert_eq!(walks, 1);
        // At most three passes over the seven-slot prefix, one over the
        // DAG (root plus two slots per level) and one final mismatched atom.
        assert!((45..=3 * 7 + 37 + 1).contains(&visits), "{visits} visits");
    }
}
