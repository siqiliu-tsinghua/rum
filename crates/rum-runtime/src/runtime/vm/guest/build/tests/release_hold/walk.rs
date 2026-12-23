use super::*;
use crate::runtime::{SharedExpr, vm::machine::probe::POLL_HOOK};
use std::cell::Cell;

fn held(value: Expr) -> Expr {
    Expr::call(system_expr("Hold"), vec![value])
}

#[test]
fn release_hold_rejects_lookalikes_and_shares_opaque_and_unchanged_positions() {
    let mut s = Session::new();
    for name in [
        "Hold",
        "HoldForm",
        "HoldComplete",
        "HoldPattern",
        "HoldFirst",
        "HoldRest",
        "HoldAll",
        "HoldAllComplete",
    ] {
        let head = Expr::Atom(Atom::Symbol(Symbol::with_identity("System`", name, 71)));
        let original = Expr::call(head.clone(), vec![held(Expr::small_integer(2))]);
        let expected = Expr::call(head, vec![Expr::small_integer(2)]);
        assert_eq!(
            s.release_hold_once(&original).unwrap().unwrap(),
            expected,
            "{name}"
        );
        let call = Expr::call(system_expr("ReleaseHold"), vec![original]);
        assert_eq!(s.evaluate(call).unwrap(), expected, "{name}");
    }
    let input: SharedArgs = vec![held(Expr::small_integer(1))].into();
    let opaque = Expr::call_with_shared_args(system_expr("LazyList"), input.clone());
    let ordinary = Expr::call_with_shared_args(Expr::symbol("f"), input.clone());
    let other = Expr::call_with_shared_args(Expr::symbol("g"), input);
    let unchanged = s.lower_text("p[1]").unwrap();
    let call = Expr::call(
        Expr::symbol("h"),
        vec![opaque.clone(), ordinary, other, unchanged.clone()],
    );
    let Expr::Call { args, .. } = s.release_hold_once(&call).unwrap().unwrap() else {
        panic!()
    };
    for (i, original) in [(0, &opaque), (3, &unchanged)] {
        assert!(s.release_hold_once(original).unwrap().is_none());
        let (Expr::Call { head, args: a }, Expr::Call { head: h, args: b }) = (&args[i], original)
        else {
            panic!()
        };
        assert!(SharedExpr::ptr_eq(head, h) && SharedArgs::ptr_eq(a, b));
    }
    let (Expr::Call { args: a, .. }, Expr::Call { args: b, .. }) = (&args[1], &args[2]) else {
        panic!()
    };
    assert_eq!(a.as_slice(), &[Expr::small_integer(1)]);
    assert!(SharedArgs::ptr_eq(a, b));
    let head = SharedExpr::new(held(system_expr("Plus")));
    let left = Expr::call_shared(head.clone(), vec![Expr::small_integer(2)].into());
    let right = Expr::call_shared(head, vec![Expr::small_integer(3)].into());
    let data = Expr::call(Expr::symbol("h"), vec![left, right]);
    let Expr::Call { args, .. } = s.release_hold_once(&data).unwrap().unwrap() else {
        panic!()
    };
    let (Expr::Call { head: a, .. }, Expr::Call { head: b, .. }) = (&args[0], &args[1]) else {
        panic!()
    };
    assert_eq!(a.as_ref(), &system_expr("Plus"));
    assert!(SharedExpr::ptr_eq(a, b));
}

#[test]
fn release_hold_deep_shared_dag_charges_only_rebuilt_slots() {
    const LEVELS: usize = 4096;
    let mut s = Session::new();
    let mut source = held(Expr::small_integer(1));
    for _ in 0..LEVELS {
        source = Expr::call(Expr::symbol("f"), vec![source.clone(), source]);
    }
    s.set_generated_element_limit(2 * LEVELS - 1);
    assert!(
        matches!(s.release_hold_once(&source), Err(EvalError::GeneratedElementLimitExceeded{limit}) if limit==2*LEVELS-1)
    );
    s.set_generated_element_limit(2 * LEVELS);
    let mut output = s.release_hold_once(&source).unwrap().unwrap();
    assert!(s.release_hold_once(&output).unwrap().is_none());
    // Walk both chains down together so the test itself never recursively
    // drops the last reference to a deep input or answer.
    for i in 0..LEVELS {
        let (Expr::Call { head, args }, Expr::Call { head: h, args: a }) = (source, output) else {
            panic!()
        };
        assert!(SharedExpr::ptr_eq(&head, &h));
        if i + 1 < LEVELS {
            let [
                Expr::Call { args: left, .. },
                Expr::Call { args: right, .. },
            ] = a.as_slice()
            else {
                panic!()
            };
            assert!(SharedArgs::ptr_eq(left, right));
        }
        source = args[0].clone();
        output = a[0].clone();
    }
    assert_eq!(output, Expr::small_integer(1));
    assert_eq!(source, held(output));
}

#[test]
fn release_hold_checks_walk_capacity_and_owned_atoms_before_the_tail() {
    let mut s = Session::new();
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let base = s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap();
    let plain = Expr::call(Expr::symbol("f"), vec![Expr::small_integer(1)]);
    s.current_memory_limit = Some(base);
    assert!(s.enforce_active_memory_limit_for_projected_bytes(0).is_ok());
    assert!(
        matches!(s.release_hold_once(&plain), Err(EvalError::MemoryConstraintExceeded{limit}) if limit==base)
    );
    let payload = held(Expr::string("a".repeat(8192)));
    s.current_memory_limit = Some(base + 8191);
    assert!(matches!(
        s.release_hold_once(&payload),
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    assert!(matches!(
        s.release_hold_once(&Expr::string("a".repeat(8192))),
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    s.current_memory_limit = Some(base + 8192);
    assert_eq!(
        s.release_hold_once(&payload).unwrap(),
        Some(Expr::string("a".repeat(8192)))
    );
    let wide = Expr::call(Expr::symbol("f"), vec![held(Expr::small_integer(7)); 1024]);
    s.current_memory_limit = Some(base + 1024 * size_of::<Expr>());
    assert!(matches!(
        s.release_hold_once(&wide),
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    s.current_memory_limit = Some(base + 1024 * size_of::<Expr>() + 4096);
    assert!(s.release_hold_once(&wide).unwrap().is_some());
    assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(base));
}

#[test]
fn release_hold_polls_during_the_walk_and_rebuild() {
    thread_local! {static REMAINING: Cell<usize> = const { Cell::new(0) };}
    let mut values = vec![Expr::small_integer(1); 1024];
    values.push(held(Expr::small_integer(2)));
    let data = Expr::call(Expr::symbol("f"), values);
    for at in [30, 3500] {
        let mut s = Session::new();
        let request = s.accept_cancellable_request().unwrap();
        s.install_accepted_request(request).unwrap();
        s.begin_top_level_interrupt_budget();
        REMAINING.set(at);
        POLL_HOOK.set(Some(|s| {
            REMAINING.set(REMAINING.get() - 1);
            if REMAINING.get() == 0 {
                s.request_cancel_handle().cancel();
            }
        }));
        let result = s.release_hold_once(&data);
        POLL_HOOK.set(None);
        assert_eq!(REMAINING.get(), 0);
        assert!(matches!(result, Err(EvalError::Cancelled)));
    }
    let mut s = Session::new();
    s.current_time_deadline = Some(std::time::Instant::now());
    assert!(matches!(
        s.release_hold_once(&data),
        Err(EvalError::TimeConstraintExceeded)
    ));
}
