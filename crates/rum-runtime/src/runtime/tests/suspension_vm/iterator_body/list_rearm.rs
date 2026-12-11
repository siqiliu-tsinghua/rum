use super::*;
use crate::runtime::vm::{guest::own_value, machine::probe::with_turn_observer};
use std::{cell::Cell, rc::Rc};

const BODY: &str = "{4,3,2,1}";
const LOOP: &str = "Do[{4,3,2,1},{i,{7,2,19}}]";

// Select the *unissued* delivery, not the trip counter after its effect.
fn at_trip(m: &Machine, trip: usize) -> bool {
    m.program.body_deliveries == trip - 1
        && matches!(m.frames.last(), Some(Frame::Scope(sc)) if sc.parked_literal_delivery())
}

#[test]
fn only_the_named_small_integer_list_advances_in_place() {
    let _entry = NativeStackEntry::enter();
    for (source, advances) in [
        (LOOP, 2),
        ("Do[{-7},{i,3}]", 2),
        ("Do[{1,2,3,4},{i,1}]", 0),
        ("Do[{1,2,3,4},3]", 0),
        ("Do[{i,2,3,4},{i,3}]", 0),
        ("Do[{1,2,3,4,5},{i,3}]", 0),
        ("Do[{},{i,3}]", 0),
        ("Do[{1234567890123456789012345},{i,3}]", 0),
        ("Do[{1->2},{i,3}]", 0),
    ] {
        let mut s = session();
        let mut m = machine(&mut s, source, BODY);
        assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
        assert_eq!(m.program.interior_advances, advances, "{source}");
        if advances != 0 {
            assert_eq!(m.program.body_deliveries, 3, "including the last trip");
        }
        assert!(m.frames.is_empty());
    }
}

/// Exporting (without triggering) a debugger leaves the ordinary hosted path
/// intact. Inject the same change in both arms *after* the first delivery.
#[test]
fn live_observers_keep_the_second_binding_and_restore_its_caller() {
    let _entry = NativeStackEntry::enter();
    for change in ["pause", "step", "debugger", "meter", "deadline", "monitor"] {
        let mut reference = None;
        for ordinary in [true, false] {
            let mut s = session();
            s.eval_request("i=99").unwrap();
            let i = *expr_as_symbol(&s.lower_text("i").unwrap()).unwrap();
            let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
            let mut m = machine(&mut s, &format!("{{73,{LOOP},i}}"), BODY);
            let mark = m.program.watermark();
            let fired = Rc::new(Cell::new(false));
            let seen = fired.clone();
            let mut result = with_turn_observer(
                Box::new(move |m, s| {
                    if at_trip(m, 2) && !seen.replace(true) {
                        assert_eq!(m.program.interior_advances, usize::from(!ordinary));
                        assert_eq!(own_value(s, i)?, Some(Expr::small_integer(2)));
                        assert_eq!(m.values, [Expr::small_integer(73)]);
                        match change {
                            "pause" => s.vm_pause_handle().unwrap().request_pause(),
                            "step" => s.engine.resume_step(true),
                            "debugger" => drop(s.vm_pause_handle().unwrap()),
                            "meter" => {
                                s.current_memory_limit = Some(usize::MAX);
                                s.note_accounting_arm();
                            }
                            "deadline" => {
                                s.eval_deadline = Some(
                                    std::time::Instant::now() + std::time::Duration::from_secs(60),
                                )
                            }
                            "monitor" => {
                                s.push_accounted_monitor_scope(MonitorScope {
                                    display_expr: Expr::small_integer(1),
                                    evaluation_monitor: None,
                                    step_monitor: None,
                                    last_display: None,
                                });
                                s.monitor_callbacks_enabled = false;
                            }
                            _ => unreachable!(),
                        }
                    }
                    Ok(())
                }),
                || m.run_until_input(&mut s),
            );
            assert!(fired.get(), "{change}");
            if matches!(change, "pause" | "step") {
                assert!(matches!(result, Err(EvalError::VmPaused)));
                let stepped = change == "step";
                assert!(at_trip(&m, if stepped { 3 } else { 2 }));
                assert_eq!(
                    own_value(&s, i).unwrap(),
                    Some(Expr::small_integer(if stepped { 19 } else { 2 }))
                );
                s.engine.resume_step(false);
                result = m.run_until_input(&mut s);
            }
            assert_eq!(result.unwrap(), s.lower_text("{73,Null,99}").unwrap());
            assert_eq!(
                m.program.interior_advances,
                usize::from(!ordinary),
                "{change}"
            );
            assert!(m.frames.is_empty());
            assert_eq!(m.program.watermark(), mark);
            if change == "meter" {
                s.assert_maintained_memory_accounting();
                s.current_memory_limit = None;
            }
            let next = s.eval_request("i").unwrap();
            assert_eq!(next.value, Expr::small_integer(99));
            let state = (counts(&m), m.program.body_deliveries, next);
            if ordinary {
                reference = Some(state);
            } else {
                assert_eq!(Some(state), reference, "{change}");
            }
        }
    }
}

#[test]
fn stale_list_at_the_second_delivery_compiles_the_original_body_once() {
    let _entry = NativeStackEntry::enter();
    for ordinary in [true, false] {
        let mut s = session();
        let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
        let mut m = machine(&mut s, LOOP, BODY);
        with_turn_observer(
            Box::new(move |m, s| {
                if at_trip(m, 2) {
                    assert_eq!(m.program.interior_advances, usize::from(!ordinary));
                    let list = Symbol::system("List");
                    s.set_attribute_set_for_symbol(
                        list,
                        s.attribute_set_for_symbol(&list).with(Attribute::Orderless),
                    );
                }
                Ok(())
            }),
            || assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null")),
        );
        assert_eq!(counts(&m), (1, 2), "original body, both remaining trips");
        assert_eq!(m.program.interior_advances, usize::from(!ordinary));
    }
}

#[test]
fn cancelling_an_active_delivery_restores_the_binding_before_the_next_request() {
    for trip in [2, 3] {
        let mut reference = None;
        for ordinary in [true, false] {
            let mut s = session();
            let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
            s.eval_request("i=99;journal=0").unwrap();
            let i = *expr_as_symbol(&s.lower_text("i").unwrap()).unwrap();
            let ticket = s.request_cancel_handle();
            let fired = Rc::new(Cell::new(false));
            let seen = fired.clone();
            let response = with_turn_observer(
                Box::new(move |m, s| {
                    if at_trip(m, trip) && !seen.replace(true) {
                        assert_eq!(
                            own_value(s, i)?,
                            Some(Expr::small_integer(if trip == 2 { 2 } else { 19 }))
                        );
                        assert_eq!(
                            m.program.interior_advances,
                            if ordinary { 0 } else { trip - 1 }
                        );
                        ticket.cancel();
                    }
                    Ok(())
                }),
                || {
                    s.eval_request(&format!(
                        "WithCleanup[WithCleanup[{LOOP},journal=10*journal+1],journal=10*journal+2]"
                    ))
                },
            )
            .unwrap();
            assert!(fired.get());
            assert_eq!(response.termination, Some(EvalTerminationReason::Cancelled));
            let next = s.eval_request("{i,journal}").unwrap();
            assert_eq!(next.value, s.lower_text("{99,0}").unwrap());
            let pair = (response, next);
            if ordinary {
                reference = Some(pair);
            } else {
                assert_eq!(Some(pair), reference);
            }
        }
    }
}

#[test]
fn a_parked_delivery_resumes_on_a_smaller_stack_and_returns_to_its_caller() {
    let mut reference = None;
    for ordinary in [true, false] {
        let mut s = std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(move || {
                let mut s = session();
                s.eval_request(&format!("i=99; f[0]:=({LOOP};Return[i])"))
                    .unwrap();
                let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
                let wait = with_turn_observer(
                    Box::new(move |m, s| {
                        if at_trip(m, 2) {
                            assert_eq!(m.program.interior_advances, usize::from(!ordinary));
                            s.vm_pause_handle().unwrap().request_pause();
                        }
                        Ok(())
                    }),
                    || s.eval_request(r#"{73,f[0],InputString["after"]}"#),
                )
                .unwrap_err();
                assert_eq!(wait.error, SessionRequestError::Paused);
                s
            })
            .unwrap()
            .join()
            .unwrap();
        let completed = std::thread::Builder::new()
            .stack_size(2 << 20)
            .spawn(move || {
                let wait = s.resume_paused_vm_request(false).unwrap_err();
                assert_eq!(
                    wait.error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new("after")
                    }
                );
                let done = s.resume_eval_request_with_input("ok").unwrap();
                assert_eq!(done.value, s.lower_text(r#"{73,99,"ok"}"#).unwrap());
                (wait, done, s.eval_request("i").unwrap())
            })
            .unwrap()
            .join()
            .unwrap();
        if ordinary {
            reference = Some(completed);
        } else {
            assert_eq!(Some(completed), reference);
        }
    }
}
