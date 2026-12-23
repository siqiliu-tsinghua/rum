use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::{frames::Frame, machine::Machine};
use crate::runtime::{CallStabilityCacheKey, EvalError, Session, TraceEvent, test_builtins};
use std::cell::Cell;

thread_local! {
    pub(super) static REBUILDS: Cell<usize> = const { Cell::new(0) };
    pub(super) static INSTANTIATIONS: Cell<usize> = const { Cell::new(0) };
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
fn ordinary_completion_borrows_only_untraced_sources_and_charges_changed_roots() {
    use crate::runtime::vm::{bytecode::Instruction, guest::Op};

    let _entry = NativeStackEntry::enter();
    for tracing in [false, true] {
        for (changed, delegated) in [(false, false), (true, false), (true, true)] {
            let mut s = Session::new();
            test_builtins::register_test_rewrite_builtins(&mut s);
            s.enable_tracing(tracing);
            s.set_evaluation_pass_limit(2);
            let before = s.lower_text("MatchQ[1,_Integer]").unwrap();
            let after = if changed {
                system_expr("True")
            } else {
                before.clone()
            };
            // Start at the real FinishCall with its answer already on the stack.
            let mut m = Machine::new(&s, before.clone()).unwrap();
            let Some(Frame::Code(code)) = m.frames.last_mut() else {
                panic!()
            };
            let block = &m.program.blocks[code.block];
            assert!(matches!(
                block.last(),
                Some(Instruction::Guest(Op::FinishCall(_)))
            ));
            code.pc = block.len() - 1;
            code.passes = 2;
            code.delegated = delegated;
            m.values.push(after.clone());
            INSTANTIATIONS.take();
            let result = m.run_until_input(&mut s);
            assert_eq!(INSTANTIATIONS.take(), usize::from(tracing));
            if changed && !delegated {
                assert!(matches!(
                    result,
                    Err(EvalError::EvaluationPassLimitExceeded { limit: 2 })
                ));
            } else {
                assert_eq!(result.unwrap(), after);
            }
            let events = s.take_trace();
            if tracing && changed && !delegated {
                assert_eq!(events, [TraceEvent::EvaluationPass { before, after }]);
            } else {
                assert!(events.is_empty(), "{events:?}");
            }
        }
    }
}

#[test]
fn ordinary_completion_keeps_only_the_stored_list_proof_and_reissues_unstable_answers() {
    let _entry = NativeStackEntry::enter();
    for borrowed in [false, true] {
        let mut s = Session::new();
        s.eval_text("later:=8").unwrap();
        let mut m = Machine::default();
        let list = s.lower_text("{1,2}").unwrap();
        let Expr::Call { head, args } = &list else {
            panic!()
        };
        let key = CallStabilityCacheKey::new(head, args);
        for source in ["{1,2}", "Global`Set[x,{1,2}]", "x={1,2}"] {
            let before = s.lower_text(source).unwrap();
            assert!(!s.call_stability_cache.contains_key(&key));
            if borrowed {
                m.finish_call::<false>(
                    &mut s,
                    CallComparison::compare(&before, &list),
                    list.clone(),
                )
                .unwrap();
            } else {
                m.finish_call::<false>(&mut s, &before, list.clone())
                    .unwrap();
            }
            assert_eq!(m.values.pop().as_ref(), Some(&list));
        }
        assert!(s.call_stability_cache[&key].stable);
        let symbol = Expr::symbol("later");
        if borrowed {
            m.finish_call::<false>(&mut s, CallComparison::compare(&list, &symbol), symbol)
                .unwrap();
        } else {
            m.finish_call::<false>(&mut s, &list, symbol).unwrap();
        }
        assert!(matches!(m.frames.last(), Some(Frame::Code(code)) if code.passes == 2));
        assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(8));
    }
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
    m.finish_call::<false>(&mut s, changed, list.clone())
        .unwrap();
    assert_eq!(m.values.pop(), Some(list));
    assert!(s.call_stability_cache[&key].stable);
    m.finish_call::<false>(&mut s, reissue, symbol).unwrap();
    assert!(matches!(m.frames.last(), Some(Frame::Code(code)) if code.passes == 2));
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(8));
}

#[test]
fn settled_selection_charges_changed_pass_without_publishing_stability() {
    use crate::runtime::vm::{bytecode::Instruction, guest::Op, machine::settled};
    let _entry = NativeStackEntry::enter();
    for trace in [false, true] {
        for limit in [1, 2] {
            let mut s = Session::new();
            s.enable_tracing(trace);
            s.set_evaluation_pass_limit(limit);
            let before = s.lower_text("Quiet[Part[{1},3]]").unwrap();
            let after = s.lower_text("Part[{1},3]").unwrap();
            let mut m = Machine::new(&s, before.clone()).unwrap();
            let Some(Frame::Code(code)) = m.frames.last_mut() else {
                panic!()
            };
            let block = &m.program.blocks[code.block];
            assert!(matches!(
                block.last(),
                Some(Instruction::Guest(Op::FinishCall(_)))
            ));
            code.pc = block.len() - 1;
            code.passes = 1;
            settled::record(&mut m.state, &s, 1, 0, &after);
            m.values.push(after.clone());
            let result = m.run_until_input(&mut s);
            if limit == 1 {
                assert!(matches!(
                    result,
                    Err(EvalError::EvaluationPassLimitExceeded { limit: 1 })
                ));
            } else {
                assert_eq!(result.unwrap(), after);
                assert!(s.messages.is_empty());
            }
            let Expr::Call { head, args } = &after else {
                panic!()
            };
            assert!(
                !s.call_stability_cache
                    .get(&CallStabilityCacheKey::new(head, args))
                    .is_some_and(|v| v.stable)
            );
            let events = s.take_trace();
            if trace {
                assert_eq!(events, [TraceEvent::EvaluationPass { before, after }]);
            } else {
                assert!(events.is_empty());
            }
        }
    }
}
