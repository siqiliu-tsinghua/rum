use super::*;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;
use crate::runtime::vm::{
    frames::Frame,
    machine::{
        Machine,
        probe::{POLL_HOOK, run_to_boundary, with_turn_observer},
    },
    oracle::events::Hooks,
};
use std::cell::Cell;

fn cursor(s: &Session, subject: &str) -> Reconstruction {
    let value = s.lower_text(subject).unwrap();
    let pattern = s.lower_text("pair[1,2]").unwrap();
    Reconstruction::new(Symbol::system("MatchQ"), vec![value, pattern].into(), 1)
}

#[test]
fn only_private_handoffs_join_both_issues_and_the_final_return() {
    for (subject, answer) in [("pair[1,2]", "True"), ("pair[2,1]", "False")] {
        for mode in ["turns", "events", "monitor", "private"] {
            let mut s = session();
            let run = |s: &mut Session| {
                let mut c = cursor(s, subject);
                let p = Program::default();
                let mut values = vec![Expr::small_integer(81)];
                let mut steps = Vec::new();
                for _ in 0..6 {
                    match c.advance(s, &mut values, &p).unwrap() {
                        Step::Continue => steps.push("continue"),
                        Step::Evaluate(expr) => {
                            let source = if values.len() == 1 {
                                subject
                            } else {
                                "pair[1,2]"
                            };
                            assert_eq!(expr, s.lower_text(source).unwrap());
                            steps.push("evaluate");
                            values.push(expr);
                        }
                        Step::Return(value) => {
                            assert_eq!(value, system_expr(answer));
                            assert_eq!(values, [Expr::small_integer(81)]);
                            assert!(c.work.is_empty());
                            steps.push("return");
                            return steps;
                        }
                    }
                }
                panic!("no return after {steps:?}");
            };
            let (steps, log) = probe::exact::observe(None, None, || match mode {
                "turns" => with_turn_observer(Box::new(|_, _| Ok(())), || run(&mut s)),
                "events" => s.with_vm_events(
                    Symbol::system("MatchQ"),
                    Hooks {
                        inspect: |_, _, _| (),
                        issue: None,
                    },
                    run,
                ),
                "monitor" => {
                    s.monitor_callbacks_enabled = false;
                    s.monitor_scopes.push(MonitorScope {
                        display_expr: system_expr("Null"),
                        evaluation_monitor: None,
                        step_monitor: None,
                        last_display: None,
                    });
                    run(&mut s)
                }
                _ => run(&mut s),
            });
            assert_eq!(log.admissions, 1, "{mode}");
            assert_eq!(log.polls, [5], "{mode}");
            if mode == "private" {
                assert_eq!(steps, ["evaluate", "evaluate", "return"]);
            } else {
                assert_eq!(
                    steps,
                    [
                        "continue", "evaluate", "continue", "evaluate", "continue", "return"
                    ],
                    "{mode}"
                );
            }
        }
    }
}

#[test]
fn a_late_observer_restores_the_pattern_issue_turn() {
    for mode in [
        "profile",
        "trace",
        "debugger",
        "meter",
        "time",
        "lexical",
        "pass limit",
    ] {
        let mut s = session();
        let mut p = Program::default();
        let mut c = cursor(&s, "pair[1,2]");
        let mut values = vec![Expr::small_integer(81)];
        let Step::Evaluate(value) = c.advance(&mut s, &mut values, &p).unwrap() else {
            panic!("expected joined subject issue");
        };
        values.push(value);
        let _profile = (mode == "lexical").then(profiling::tests::engine_support::enabled);
        match mode {
            "profile" => p.profile = Some(Box::default()),
            "trace" => s.enable_tracing(true),
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "meter" => s.current_memory_limit = Some(usize::MAX),
            "time" => s.current_time_deadline = Some(std::time::Instant::now()),
            "pass limit" => s.set_evaluation_pass_limit(1),
            _ => (),
        }
        assert!(
            matches!(c.advance(&mut s, &mut values, &p), Ok(Step::Continue)),
            "{mode}"
        );
        assert!(
            matches!(c.work.as_slice(), [Work::MatchPrepared(true), Work::Eval(e)] if e == &values[1])
        );
    }
}

#[test]
fn a_joined_return_cannot_hide_an_extra_result_slot() {
    let mut s = session();
    let p = Program::default();
    let pair = s.lower_text("pair[1,2]").unwrap();
    let mut values = vec![Expr::small_integer(81), pair.clone(), pair];
    let mut c = Reconstruction::with_work(Work::MatchPrepared(true), 0);
    assert!(matches!(
        c.advance(&mut s, &mut values, &p),
        Ok(Step::Continue)
    ));
    assert_eq!(values, [Expr::small_integer(81), system_expr("True")]);
    assert!(
        matches!(c.advance(&mut s, &mut values, &p), Err(EvalError::VmError(message)) if message == "invalid reconstruction result slot")
    );
}

#[test]
fn cancellation_sees_the_same_pending_operands_and_result_slot() {
    thread_local! { static LEFT: Cell<usize> = const { Cell::new(0) }; }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            POLL_HOOK.set(None);
        }
    }
    let _entry = native_stack_guard::NativeStackEntry::enter();
    for up in [false, true] {
        // Six cursor polls, two real operand evaluations, two children + three match polls.
        let operand = if up { 5 } else { 3 };
        for at in [2, 4 + operand, 6 + operand * 2 + 5] {
            let mut ordinary = None;
            for expanded in [true, false] {
                let mut s = session();
                if up {
                    s.eval_request("tag /: other[tag] := 7").unwrap();
                }
                let _ticket = s.request_cancel_handle();
                s.activate_pending_accepted_request().unwrap();
                s.begin_top_level_interrupt_budget();
                let mut m = Machine::default();
                m.values.push(Expr::small_integer(81));
                m.push_frame(Frame::Reconstruct(Box::new(cursor(&s, "pair[2,1]"))));
                LEFT.set(at);
                assert!(POLL_HOOK.get().is_none());
                let _restore = Restore;
                POLL_HOOK.set(Some(|s| {
                    LEFT.set(LEFT.get() - 1);
                    if LEFT.get() == 0 {
                        s.request_cancel_handle().cancel();
                    }
                }));
                let mut run = || run_to_boundary(&mut m, &mut s, &mut Default::default());
                let result = if expanded {
                    with_turn_observer(Box::new(|_, _| Ok(())), run)
                } else {
                    run()
                };
                assert!(matches!(result, Err(EvalError::Cancelled)), "{up} {at}");
                assert_eq!(LEFT.get(), 0);
                let Some(Frame::Reconstruct(c)) = m.frames.last() else {
                    panic!("cancelled in child: up={up}, at={at}");
                };
                if at == 2 {
                    assert!(matches!(
                        c.work.as_slice(),
                        [Work::MatchPrepared(true), Work::Prepare(_), Work::Eval(e)]
                            if e == &s.lower_text("pair[2,1]").unwrap()
                    ));
                } else if at == 4 + operand {
                    assert!(matches!(
                        c.work.as_slice(),
                        [Work::MatchPrepared(true), Work::Eval(e)] if e == &s.lower_text("pair[1,2]").unwrap()
                    ));
                } else {
                    assert!(c.work.is_empty());
                    assert_eq!(m.values, [Expr::small_integer(81), system_expr("False")]);
                }
                let state = (m.payload_bytes(), c.work.capacity(), m.values.clone());
                if expanded {
                    ordinary = Some(state);
                } else {
                    assert_eq!(Some(state), ordinary, "up={up}, at={at}");
                }
            }
        }
    }
}

#[test]
fn joined_issues_spend_output_interval_polls_not_immediate_interrupts() {
    let mut s = session();
    let ticket = s.request_cancel_handle();
    s.activate_pending_accepted_request().unwrap();
    s.begin_top_level_interrupt_budget();
    let mut c = cursor(&s, "pair[1,2]");
    let mut values = vec![Expr::small_integer(81)];
    let segment = s.engine.enter_segment(false);
    ticket.cancel();
    s.engine.output_cancelled();
    for _ in 0..2 {
        let Step::Evaluate(expr) = c.advance(&mut s, &mut values, &Program::default()).unwrap()
        else {
            panic!("expected joined issue");
        };
        values.push(expr);
    }
    let mut remaining = 0;
    while s.engine.within_output_interval() {
        remaining += 1;
    }
    s.engine.leave_segment(segment);
    assert_eq!(remaining, Machine::MAX_SIMPLE_RUN - 2);
}
