use super::*;
use crate::runtime::scoping::identity::FreshClass;
use crate::runtime::{SymbolDefinition, SymbolExprMap, substitute_rule_bindings_for_rhs};
use std::collections::BTreeSet;

fn atom(symbol: Symbol) -> Expr {
    Expr::Atom(Atom::Symbol(symbol))
}

fn minted(class: FreshClass, name: &str) -> Symbol {
    Symbol::with_identity(GLOBAL_CONTEXT, name, class.mint().unwrap())
}

fn graph(gap: usize) -> Session {
    let mut s = Session::new();
    let first = minted(FreshClass::Local, "zStem");
    let a = minted(FreshClass::Alpha, "arg");
    for _ in 0..gap {
        FreshClass::Local.mint().unwrap();
        FreshClass::Alpha.mint().unwrap();
    }
    let second = minted(FreshClass::Local, "aStem");
    let b = minted(FreshClass::Alpha, "arg");
    let value = Expr::call(
        atom(second),
        vec![atom(b), atom(a), atom(first), atom(second), atom(b)],
    );
    s.definitions
        .insert(named("graph"), SymbolDefinition::with_own_value(value));
    s.definitions
        .insert(first, SymbolDefinition::with_own_value(atom(a)));
    s
}

fn check_graph(s: &Session) -> [Symbol; 4] {
    let Expr::Call { head, args } = own(s, "graph") else {
        panic!("missing graph")
    };
    assert_eq!(args.len(), 5);
    let first = as_symbol(&args[2]);
    let second = as_symbol(&head);
    let a = as_symbol(&args[1]);
    let b = as_symbol(&args[0]);
    assert_eq!(first.name(), "zStem");
    assert_eq!(second.name(), "aStem");
    assert!(
        first.identity() < second.identity(),
        "rank order crosses text order"
    );
    assert_eq!(a.name(), "arg");
    assert_eq!(a.interned_id(), b.interned_id());
    assert!(a < b);
    assert_eq!(s.definition_own_value(&first), Some(atom(a)));
    assert_eq!(as_symbol(&args[3]), second);
    assert_eq!(as_symbol(&args[4]), b);
    for symbol in [first, second] {
        assert_eq!(
            FreshClass::from_fresh_id(symbol.identity().unwrap()),
            Some(FreshClass::Local)
        );
    }
    for symbol in [a, b] {
        assert_eq!(
            FreshClass::from_fresh_id(symbol.identity().unwrap()),
            Some(FreshClass::Alpha)
        );
    }
    [first, second, a, b]
}

#[test]
fn fresh_ranks_preserve_aliases_and_order_and_isolate_concurrent_reloads() {
    let original = graph(0);
    let bytes = encode(&original).unwrap();
    assert_eq!(bytes, encode(&graph(19)).unwrap());
    let mut issued = BTreeSet::new();
    let mut remember = |s: Symbol| assert!(issued.insert(s.identity().unwrap()));
    for symbol in check_graph(&original) {
        remember(symbol);
    }
    std::thread::scope(|scope| {
        let workers = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let mut allocated = Vec::new();
                    for _ in 0..8 {
                        allocated.push(minted(FreshClass::Local, "aStem"));
                        let session = import(&bytes, Session::new()).unwrap();
                        allocated.extend(check_graph(&session));
                        assert_eq!(encode(&session).unwrap(), bytes);
                        allocated.push(minted(FreshClass::Alpha, "arg"));
                    }
                    allocated
                })
            })
            .collect::<Vec<_>>();
        for worker in workers {
            for symbol in worker.join().unwrap() {
                remember(symbol);
            }
        }
    });
    assert_eq!(issued.len(), 4 + 8 * 8 * 6);
}

#[test]
fn actual_rule_rhs_alpha_rename_is_distinct_from_named_input_after_import() {
    let mut s = Session::new();
    let rhs = s
        .eval_text("HoldComplete[Module[{x}, pair[x, arg]]]")
        .unwrap()
        .value;
    let mut bindings = SymbolExprMap::default();
    bindings.insert(named("arg"), atom(named("x")));
    let substituted = substitute_rule_bindings_for_rhs(&rhs, &bindings, false);
    s.definitions.insert(
        named("saved"),
        SymbolDefinition::with_own_value(substituted),
    );
    let check = |s: &Session| {
        let Expr::Call { args, .. } = own(s, "saved") else {
            panic!()
        };
        let Expr::Call { args, .. } = &args[0] else {
            panic!()
        };
        let Expr::Call { args: locals, .. } = &args[0] else {
            panic!()
        };
        let Expr::Call { args: pair, .. } = &args[1] else {
            panic!()
        };
        let local = as_symbol(&locals[0]);
        assert_eq!(local, as_symbol(&pair[0]));
        assert_eq!(named("x"), as_symbol(&pair[1]));
        assert_ne!(local, named("x"));
        assert_eq!(
            FreshClass::from_fresh_id(local.identity().unwrap()),
            Some(FreshClass::Alpha)
        );
        local
    };
    let before = check(&s);
    let restored = import(&encode(&s).unwrap(), Session::new()).unwrap();
    assert_ne!(before, check(&restored));
}

#[test]
fn canonical_bytes_across_processes_and_no_new_pairs_on_repeat_import() {
    const FLAG: &str = "RUM_TEST_V1_INTERN_ORDER";
    if let Ok(order) = std::env::var(FLAG) {
        let mut s = graph(if order == "reverse" { 9 } else { 0 });
        let mut names = ["aBinaryProbe", "zBinaryProbe"];
        if order == "reverse" {
            names.reverse();
        }
        for name in names {
            eval(&mut s, &format!("{name} = HoldComplete[{name}, {name}]"));
        }
        assert!(named(names[0]).interned_id() < named(names[1]).interned_id());
        eval(&mut s, "Remove[repeated]");
        eval(&mut s, "saved = HoldComplete[repeated, repeated]");
        eval(&mut s, "Remove[repeated]");
        eval(&mut s, "other = HoldComplete[repeated, repeated]");
        let bytes = encode(&s).unwrap();
        // Warm all one-time catalog and session initializers first.
        import(&bytes, Session::new()).unwrap();
        let before = named("beforeRepeatVone").interned_id();
        for _ in 0..16 {
            let restored = import(&bytes, Session::new()).unwrap();
            assert_eq!(bytes, encode(&restored).unwrap());
            assert_eq!(own(&s, "saved"), own(&restored, "saved"));
            assert_eq!(own(&s, "other"), own(&restored, "other"));
        }
        assert_eq!(named("afterRepeatVone").interned_id(), before + 1);
        println!("SNAPSHOT_BYTES={bytes:02x?}");
        return;
    }
    let run = |order| {
        isolated(
            "canonical::canonical_bytes_across_processes_and_no_new_pairs_on_repeat_import",
            FLAG,
            order,
        )
        .split_once("SNAPSHOT_BYTES=")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .to_owned()
    };
    assert_eq!(run("forward"), run("reverse"));
}
