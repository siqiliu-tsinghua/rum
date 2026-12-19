use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::{frames::Frame, machine::Machine};
use crate::runtime::{CallStabilityCacheKey, Session};
use std::cell::Cell;

thread_local! {
    pub(super) static REBUILDS: Cell<usize> = const { Cell::new(0) };
    static EQUAL: Cell<usize> = const { Cell::new(0) };
    static CHANGED: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::runtime::vm) fn note_proof(proof: &CallComparison) {
    match proof {
        CallComparison::Equal => EQUAL.set(EQUAL.get() + 1),
        CallComparison::Changed { .. } => CHANGED.set(CHANGED.get() + 1),
    }
}

pub(in crate::runtime::vm) fn take_counts() -> (usize, usize, usize) {
    (REBUILDS.take(), EQUAL.take(), CHANGED.take())
}

#[test]
fn template_comparison_matches_instantiation_including_symbol_identities() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let x = Symbol::from_name("x");
    let fresh = s.allocate_fresh_symbol(&x);
    let local = Expr::Atom(Atom::Symbol(fresh));
    let other = Symbol::with_identity(fresh.context(), fresh.name(), 7);
    let held = |value| Expr::call(system_expr("Hold"), vec![value]);
    for raw in [
        "Hold[x]",
        "Sow[Hold[x]]",
        "Set[x]",
        "Hold[Set[x]]",
        "List[HoldComplete[x]]",
    ] {
        let source = Held::new(&s.lower_text(raw).unwrap(), &[Parameter::Named(x)]);
        let before = source.instantiate(std::slice::from_ref(&local));
        assert_ne!(source.expr, before);
        take_counts();
        for result in [
            before.clone(),
            source.expr.clone(),
            held(local.clone()),
            held(Expr::Atom(Atom::Symbol(other))),
            Expr::call(
                Expr::Atom(Atom::Symbol(Symbol::with_identity("System`", "Hold", 7))),
                vec![local.clone()],
            ),
            Expr::call(Expr::symbol("Hold"), vec![local.clone()]),
            Expr::call(system_expr("Hold"), vec![local.clone(), local.clone()]),
            Expr::small_integer(9),
        ] {
            match source.compare_symbol_chain(&fresh, &result) {
                Some(CallComparison::Equal) => assert_eq!(result, before),
                Some(CallComparison::Changed { stored_value }) => {
                    assert_ne!(result, before);
                    assert_eq!(stored_value, raw == "Set[x]");
                }
                None => panic!("no proof for {raw} vs {result}"),
            }
        }
        assert_eq!(REBUILDS.get(), 0);
    }
}

#[test]
fn template_comparison_requires_a_complete_unary_named_source_even_on_root_mismatch() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let x = Symbol::from_name("x");
    let fresh = s.allocate_fresh_symbol(&x);
    let reject = |expr: Expr, params: &[Parameter]| {
        let source = Held::new(&expr, params);
        assert!(
            source
                .compare_symbol_chain(&fresh, &Expr::small_integer(0))
                .is_none(),
            "{expr} {params:?}"
        );
    };
    let named = Parameter::Named(x);
    for raw in [
        "x",
        "Hold[]",
        "Sow[Hold[y]]",
        "Sow[Hold[x,x]]",
        "Sow[Hold[Hold[x]]]",
        "Hold[Evaluate[x]]",
        "Hold[Unevaluated[x]]",
        "Hold[Sequence[x]]",
        "Hold[f[x]]",
        "Hold[Function[x,x]]",
        "Hold[Module[{x}, x]]",
        "Hold[Slot[1]]",
        "f[x][x]",
    ] {
        reject(s.lower_text(raw).unwrap(), &[named]);
    }
    let raw = s.lower_text("Hold[x]").unwrap();
    reject(raw.clone(), &[Parameter::Slot(1)]);
    reject(
        raw.clone(),
        &[named, Parameter::Named(Symbol::from_name("y"))],
    );
    reject(
        raw,
        &[Parameter::Named(Symbol::with_identity("Global`", "x", 7))],
    );
    reject(
        s.lower_text("Hold[Null]").unwrap(),
        &[Parameter::Named(Symbol::system("Null"))],
    );
    let fake = Expr::Atom(Atom::Symbol(Symbol::with_identity("System`", "Hold", 7)));
    reject(
        Expr::call(
            system_expr("Sow"),
            vec![Expr::call(fake, vec![Expr::symbol("x")])],
        ),
        &[named],
    );
}

#[test]
fn template_comparison_preserves_set_proof_and_reissues_unstable_results() {
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let x = Symbol::from_name("x");
    let fresh = s.allocate_fresh_symbol(&x);
    let compare = |raw, answer: &Expr| {
        Held::new(&s.lower_text(raw).unwrap(), &[Parameter::Named(x)])
            .compare_symbol_chain(&fresh, answer)
            .unwrap()
    };
    let list = s.lower_text("{1,2}").unwrap();
    let changed = compare("Set[x]", &list);
    let symbol = Expr::symbol("later");
    let reissue = compare("Hold[x]", &symbol);
    // A delayed value must really re-enter Code, not deliver an immediate scalar.
    s.eval_text("later:=8").unwrap();
    let Expr::Call { head, args } = &list else {
        panic!()
    };
    let key = CallStabilityCacheKey::new(head, args);
    assert!(!s.call_stability_cache.contains_key(&key));
    let mut m = Machine::default();
    m.finish_compared_call(&mut s, None, changed, list.clone())
        .unwrap();
    assert_eq!(m.values.pop(), Some(list));
    assert!(s.call_stability_cache[&key].stable);
    m.finish_compared_call(&mut s, None, reissue, symbol)
        .unwrap();
    assert!(matches!(m.frames.last(), Some(Frame::Code(code)) if code.passes == 2));
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(8));
}
