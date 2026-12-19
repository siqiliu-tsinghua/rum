use super::*;
use crate::runtime::evaluation_cache::stability::symbol_stability_bloom;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::{UPVALUE_COLLECTIONS, collect_upvalue_candidate_symbols};

#[test]
fn held_bloom_matches_ordered_tags_without_collecting() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let head = Symbol::system("Hold");
    let seed = symbol_stability_bloom(&head);
    let generated = s.allocate_fresh_symbol(&Symbol::from_name("local"));
    let mut wide = (0..20)
        .map(|i| Expr::symbol(format!("tag{i}")))
        .collect::<Vec<_>>();
    wide.extend([wide[0].clone(), s.lower_text("tag1[deep]").unwrap()]);
    let cases = [
        (vec![Expr::symbol("a")], true),
        (vec![Expr::Atom(Atom::Symbol(generated))], true),
        (
            vec![Expr::Atom(Atom::Symbol(Symbol::with_identity(
                "Global`", "a", 9,
            )))],
            true,
        ),
        (vec![], true),
        (vec![Expr::small_integer(1)], true),
        (vec![s.lower_text("tag[inner[nonTag$77]]").unwrap()], true),
        (vec![s.lower_text("f[x][y]").unwrap()], true),
        // b first occurs at a deeper, non-tag position.
        (
            vec![
                s.lower_text("a[b,inner]").unwrap(),
                Expr::symbol("b"),
                Expr::symbol("a"),
                Expr::Atom(Atom::Symbol(generated)),
            ],
            true,
        ),
        (wide, true),
        (vec![s.lower_text("Evaluate[x]").unwrap()], false),
        (vec![s.lower_text("Unevaluated[x]").unwrap()], false),
        (
            vec![
                s.lower_text("Sequence[x,y]").unwrap(),
                Expr::symbol("later"),
            ],
            false,
        ),
        (
            vec![
                s.lower_text("f[Evaluate[x],Unevaluated[y],Sequence[]]")
                    .unwrap(),
            ],
            true,
        ),
        (vec![s.lower_text("Evaluate[x,y]").unwrap()], true),
    ];
    for (args, stable) in cases {
        let mut bloom = seed;
        let start = UPVALUE_COLLECTIONS.get();
        for symbol in collect_upvalue_candidate_symbols(&args) {
            bloom.union_assign(symbol_stability_bloom(&symbol));
        }
        assert_eq!(
            UPVALUE_COLLECTIONS.get(),
            start + 1,
            "calibrate collector probe"
        );
        let expected = (stable, bloom);
        assert_eq!(
            hold_literal_stability_with_bloom(&args, seed),
            expected,
            "{args:?}"
        );
        let held = Expr::call(system_expr("Hold"), args);
        assert_eq!(
            s.cached_expr_stability_with_bloom(&held),
            expected,
            "{held}"
        );
        assert_eq!(
            s.cached_expr_stability_with_bloom(&held),
            expected,
            "{held}"
        );
        for depth in [0, 1] {
            s.clear_evaluation_caches();
            assert_eq!(
                s.association_rooted_cached_expr_stability_with_bloom(&held, depth),
                expected,
                "{held} depth={depth}"
            );
        }
        assert_eq!(
            UPVALUE_COLLECTIONS.get(),
            start + 1,
            "held proof collected tags for {held}"
        );
    }
}

#[test]
fn held_bloom_invalidates_on_new_tag_upvalue() {
    let _entry = NativeStackEntry::enter();
    for arg in ["tag$77", "tag$77[inner]"] {
        let mut s = Session::new();
        // A generated tag cannot accidentally collide with Hold's regular bit.
        let held = s.lower_text(&format!("Hold[{arg}]")).unwrap();
        let Expr::Call { head, args } = &held else {
            panic!()
        };
        let key = CallStabilityCacheKey::new(head, args);
        assert!(s.cached_expr_is_evaluation_stable(&held));
        let generation = s.call_stability_cache[&key].generation;
        s.eval_text(&format!("TagSetDelayed[tag$77, Hold[{arg}], 7]"))
            .unwrap();
        assert_eq!(s.call_stability_generation, generation);
        assert!(s.call_stability_cache.contains_key(&key));
        assert!(!s.cached_expr_is_evaluation_stable(&held), "{held}");
        assert_eq!(s.evaluate(held).unwrap(), Expr::small_integer(7));
    }
}
