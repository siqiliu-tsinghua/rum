use super::*;
use crate::runtime::vm::{
    machine::probe::with_turn_observer, profile, reconstruct::Reconstruction,
};

mod state;
use state::{caller, snapshot};

fn pending_matcher(s: &mut Session, program: &Program) -> Reconstruction {
    use crate::runtime::vm::feedback::Step;
    let value = s.lower_text("parentPattern[1,2]").unwrap();
    let pattern = s.lower_text("parentPattern[x_,y_]").unwrap();
    let mut cursor = Reconstruction::new(
        Symbol::system("ConfirmMatch"),
        vec![value.clone(), pattern].into(),
        0,
    );
    let mut values = Vec::new();
    assert!(matches!(
        cursor.advance(s, &mut values, program).unwrap(),
        Step::Continue
    ));
    assert!(
        matches!(cursor.advance(s, &mut values, program).unwrap(), Step::Evaluate(e) if e == value)
    );
    values.push(value);
    // ConfirmValue compiles the real matcher and retains the continuation.
    assert!(matches!(
        cursor.advance(s, &mut values, program).unwrap(),
        Step::Continue
    ));
    cursor
}

#[test]
fn cold_operand_has_fresh_owners_and_exact_caller_capacities() {
    use rum_core::{SharedArgs, SharedExpr};
    let _entry = NativeStackEntry::enter();
    for width in [1, 4, 800, 1023, 1024, 1025, 1600] {
        for up in [false, true] {
            for occupied in [false, true] {
                let input = operand(width);
                let mut ordinary = None;
                for compiled in [true, false] {
                    let mut s = session();
                    calibrate(&mut s);
                    if up {
                        s.eval_request("tag /: test[tag,1]:=7").unwrap();
                    }
                    s.clear_evaluation_caches();
                    let mut m = empty_machine(&s);
                    if occupied {
                        m.active_evaluations
                            .enter(0, s.evaluation_epoch, Expr::symbol("parentKey"))
                            .unwrap();
                    }
                    assert_eq!(m.active_evaluations.is_empty(), !occupied);
                    let prior = s.call_stability_cache.len();
                    let stride = s.stability_native_stack_poll_counter;
                    if compiled {
                        m.push_expression_compiled(&mut s, input.clone(), false)
                            .unwrap();
                    } else {
                        m.push_expression(&mut s, input.clone(), false).unwrap();
                        assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
                    }
                    assert_eq!(
                        (
                            s.call_stability_cache.len(),
                            s.stability_native_stack_poll_counter
                        ),
                        (prior, stride),
                        "query mutated session"
                    );
                    let value = m.run_until_input(&mut s).unwrap();
                    assert_eq!(value, input);
                    let (Expr::Call { head: a, args: b }, Expr::Call { head: c, args: e }) =
                        (&input, &value)
                    else {
                        panic!()
                    };
                    assert!(
                        !SharedExpr::ptr_eq(a, c) && !SharedArgs::ptr_eq(b, e),
                        "shared source escaped"
                    );
                    let state = snapshot(&m, &s);
                    if compiled {
                        ordinary = Some(state);
                    } else {
                        assert_eq!(
                            ordinary,
                            Some(state),
                            "width={width} up={up} occupied={occupied}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn cold_operand_preserves_interrupted_caller_and_cache() {
    thread_local! {
        static OBSERVED: Cell<usize> = const { Cell::new(0) };
        static INJECT: Cell<usize> = const { Cell::new(0) };
    }
    let _entry = NativeStackEntry::enter();
    let mut schedules = 0;
    for width in [1, 4, 800, 1023, 1024, 1025, 1600] {
        for up in [false, true] {
            let turns = 3 + (width - 1) / 1024 + 2 * usize::from(up);
            for prefix in [0, 3] {
                for inject in 0..=turns {
                    let mut reference = None;
                    for ordinary in [true, false] {
                        let mut s = session();
                        calibrate(&mut s);
                        if up {
                            s.eval_request("tag /: test[tag,1]:=7").unwrap();
                        }
                        s.clear_evaluation_caches();
                        let _ticket = s.request_cancel_handle();
                        s.activate_pending_accepted_request().unwrap();
                        s.begin_top_level_interrupt_budget();
                        let mut m = empty_machine(&s);
                        m.frames.push(Frame::Reconstruct(Box::new(pending_matcher(
                            &mut s, &m.program,
                        ))));
                        let before = caller(&m);
                        assert!(before.capacities.len() > 4 && !before.roots.is_empty());
                        m.values.extend((0..prefix).map(|_| Expr::small_integer(0)));
                        let expr = operand(width);
                        if ordinary {
                            m.push_expression_compiled(&mut s, expr.clone(), false)
                                .unwrap();
                        } else {
                            m.push_expression(&mut s, expr.clone(), false).unwrap();
                            assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
                        }
                        OBSERVED.set(0);
                        INJECT.set(inject);
                        POLL_HOOK.set(Some(|sess| {
                            let n = OBSERVED.get() + 1;
                            OBSERVED.set(n);
                            if n == INJECT.get() {
                                sess.request_cancel_handle().cancel();
                            }
                        }));
                        let mut profile = profile::Active::default();
                        // Inspect the live matcher caller at the cancellation boundary,
                        // or just before it consumes the completed operand.
                        let result = with_turn_observer(
                            Box::new(|m, _| {
                                if m.frames.len() == 1 {
                                    Err(EvalError::VmPaused)
                                } else {
                                    Ok(())
                                }
                            }),
                            || {
                                crate::runtime::vm::machine::probe::run_to_boundary(
                                    &mut m,
                                    &mut s,
                                    &mut profile,
                                )
                            },
                        );
                        POLL_HOOK.set(None);
                        let parked_caller = caller(&m);
                        assert_eq!(parked_caller, before);
                        if inject == 0 {
                            assert_eq!(OBSERVED.get(), turns);
                            assert!(matches!(result, Err(EvalError::VmPaused)));
                            assert_eq!(m.values.pop(), Some(expr));
                            m.frames.pop();
                        } else {
                            assert_eq!(OBSERVED.get(), inject);
                            assert!(matches!(result, Err(EvalError::Cancelled)));
                            assert!(matches!(
                                m.raise(&mut s, EvalError::Cancelled, &mut profile),
                                Err(EvalError::Cancelled)
                            ));
                        }
                        let state = (parked_caller, snapshot(&m, &s));
                        if ordinary {
                            reference = Some(state);
                        } else {
                            assert_eq!(
                                reference,
                                Some(state),
                                "width={width} up={up} prefix={prefix} interrupt={inject}"
                            );
                        }
                    }
                    schedules += 1;
                }
            }
        }
    }
    assert_eq!(schedules, 148);
    println!("cold caller, cache and owned bytes matched for {schedules} paired operand schedules");
}
