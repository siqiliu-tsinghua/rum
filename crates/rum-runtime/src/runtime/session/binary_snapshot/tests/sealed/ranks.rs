use super::*;
use crate::runtime::SymbolDefinition;
use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};

const CLASSES: [FreshClass; 3] = [FreshClass::Local, FreshClass::Sealed, FreshClass::Alpha];

fn mixed(gap: u64) -> Session {
    let mut s = session();
    eval(
        &mut s,
        r#"DefinePackage["Zulu`", Public[{f}], b = 1; a = 0; f[] := a]"#,
    );
    for class in CLASSES {
        if gap != 0 {
            class.reserve(gap).unwrap();
        }
    }
    eval(
        &mut s,
        r#"DefinePackage["Able`", PackageScope[{g}], a = 2; g[] := a]"#,
    );
    let value = |symbol| Expr::Atom(Atom::Symbol(symbol));
    let minted = |class: FreshClass| {
        value(Symbol::with_identity(
            "Zulu`Private`",
            "a",
            class.mint().unwrap(),
        ))
    };
    let first = private(&s, "Zulu`", "a");
    let last = private(&s, "Able`", "a");
    let rhs = Expr::call(
        value(last),
        vec![
            value(first),
            minted(FreshClass::Local),
            value(private(&s, "Zulu`", "b")),
            minted(FreshClass::Alpha),
            value(Symbol::new("Zulu`Private`", "a")),
            value(last),
        ],
    );
    s.definitions
        .insert(named("mixed"), SymbolDefinition::with_own_value(rhs));
    s
}

fn handles(s: &Session) -> [Symbol; 5] {
    let Expr::Call { head, args } = own(s, "mixed") else {
        panic!("missing graph")
    };
    let first = private(s, "Zulu`", "a");
    let middle = private(s, "Zulu`", "b");
    let last = private(s, "Able`", "a");
    assert_eq!(first.identity().unwrap() + 1, middle.identity().unwrap());
    assert_eq!(middle.identity().unwrap() + 1, last.identity().unwrap());
    assert_eq!(as_symbol(&head), last);
    assert_eq!(as_symbol(&args[0]), first);
    assert_eq!(as_symbol(&args[2]), middle);
    assert_eq!(as_symbol(&args[5]), last);
    assert_eq!(as_symbol(&args[4]), Symbol::new("Zulu`Private`", "a"));
    let local = as_symbol(&args[1]);
    let alpha = as_symbol(&args[3]);
    for (symbol, class) in [local, first, alpha].into_iter().zip(CLASSES) {
        assert_eq!(symbol.interned_id(), first.interned_id());
        assert_eq!(
            FreshClass::from_fresh_id(symbol.identity().unwrap()),
            Some(class)
        );
    }
    assert_eq!(s.sealed_units[0].package_context, "Able`");
    assert_eq!(s.sealed_units[1].package_context, "Zulu`");
    [local, alpha, first, middle, last]
}

#[test]
fn mixed_classes_are_canonical_and_concurrent_imports_isolate_intervals() {
    const FLAG: &str = "RUM_TEST_V1_SEALED_ORDER";
    if let Ok(order) = std::env::var(FLAG) {
        let mut names = ["a", "b"];
        if order == "reverse" {
            names.reverse();
        }
        let symbols = names.map(|name| Symbol::new("Zulu`Private`", name));
        assert!(symbols[0].interned_id() < symbols[1].interned_id());
        let mut s = mixed(if order == "reverse" { 12 } else { 0 });
        if order == "reverse" {
            s.sealed_units.reverse();
        }
        let bytes = encode(&s).unwrap();
        let prior = CLASSES.map(|c| c.last_serial());
        let all = std::thread::scope(|scope| {
            let threads = [(); 4].map(|_| {
                scope.spawn(|| {
                    let restored = import(&bytes, session()).unwrap();
                    assert_eq!(encode(&restored).unwrap(), bytes);
                    handles(&restored)
                })
            });
            threads.map(|t| t.join().unwrap())
        });
        assert_eq!(all.into_iter().flatten().collect::<BTreeSet<_>>().len(), 20);
        assert_eq!(
            CLASSES.map(|c| c.last_serial()),
            [prior[0] + 4, prior[1] + 12, prior[2] + 4]
        );
        println!("SEALED_BYTES={bytes:02x?}");
        return;
    }
    let run = |order| {
        isolated(
            "sealed::ranks::mixed_classes_are_canonical_and_concurrent_imports_isolate_intervals",
            FLAG,
            order,
        )
        .split_once("SEALED_BYTES=")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap()
        .to_owned()
    };
    assert_eq!(run("forward"), run("reverse"));
}

#[test]
fn exhausted_or_short_intervals_do_not_consume_any_other_class() {
    const FLAG: &str = "RUM_TEST_V1_SHORT_CLASS";
    let Ok(which) = std::env::var(FLAG) else {
        for class in ["local", "sealed", "alpha"] {
            isolated(
                "sealed::ranks::exhausted_or_short_intervals_do_not_consume_any_other_class",
                FLAG,
                class,
            );
        }
        return;
    };
    let bytes = encode(&mixed(3)).unwrap();
    let mut one = session();
    eval(&mut one, STATE);
    let single = encode(&one).unwrap();
    let (class, remaining) = match which.as_str() {
        "local" => (FreshClass::Local, 0),
        "sealed" => (FreshClass::Sealed, 1),
        "alpha" => (FreshClass::Alpha, 0),
        _ => panic!("unknown test class"),
    };
    class
        .reserve(MAX_SERIAL - class.last_serial() - remaining)
        .unwrap();
    let before = CLASSES.map(|c| c.last_serial());
    assert_eq!(
        import(&bytes, session()).err(),
        Some("fresh identity space exhausted")
    );
    assert_eq!(CLASSES.map(|c| c.last_serial()), before);
    if remaining == 1 {
        let s = import(&single, session()).unwrap();
        assert_eq!(
            private(&s, "StatePkg`", "state").identity(),
            Some(class.tag() | MAX_SERIAL)
        );
        assert_eq!(encode(&s).unwrap(), single);
        assert_eq!(
            import(&single, session()).err(),
            Some("fresh identity space exhausted")
        );
        assert_eq!(class.mint(), None);
    }
}
