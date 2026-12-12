use super::*;
use std::time::{Duration, Instant};

const QUERY: &str = "Replace[{1,2,3},z->0,{1}]";

pub(super) fn meter(s: &mut Session) {
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
}

#[test]
fn a_live_observer_sees_the_unissued_leaf_phase() {
    let _entry = NativeStackEntry::enter();
    for phase in [Turn::Visit, Turn::Reject, Turn::Finish] {
        for observer in [
            "trace",
            "monitor",
            "profiler",
            "debugger",
            "meter",
            "deadline",
            "inner-time",
            "step",
            "pause",
        ] {
            let mut s = session();
            let expected = s.lower_text("{1,2,3}").unwrap();
            let mut m = Machine::new(&s, s.lower_text(QUERY).unwrap()).unwrap();
            let mark = m.program.watermark();
            let (result, log) = observed(|| {
                with_turn_observer(
                    Box::new(move |m, s| {
                        if pending(m) == Some((phase, 1)) {
                            let future = Instant::now() + Duration::from_secs(60);
                            match observer {
                                "trace" => s.enable_tracing(true),
                                "monitor" => {
                                    s.push_accounted_monitor_scope(MonitorScope {
                                        display_expr: Expr::small_integer(1),
                                        evaluation_monitor: None,
                                        step_monitor: None,
                                        last_display: None,
                                    });
                                    s.monitor_callbacks_enabled = false;
                                }
                                "profiler" => m.program.profile = Some(Box::default()),
                                "debugger" => drop(s.vm_pause_handle().unwrap()),
                                "meter" => meter(s),
                                "deadline" => s.eval_deadline = Some(future),
                                "inner-time" => s.current_time_deadline = Some(future),
                                "step" => s.engine.resume_step(true),
                                "pause" => s.vm_pause_handle().unwrap().request_pause(),
                                _ => panic!("unknown observer"),
                            }
                        }
                        Ok(())
                    }),
                    || m.run_until_input(&mut s),
                )
            });
            let n = match phase {
                Turn::Visit => 4,
                Turn::Reject => 5,
                Turn::Finish => 6,
                _ => panic!("expected leaf"),
            };
            assert_eq!(log.len(), n, "{phase:?} {observer}");
            let value = if matches!(observer, "step" | "pause") {
                assert!(matches!(result, Err(EvalError::VmPaused)));
                let next = match (observer, phase) {
                    ("step", Turn::Visit) => (Turn::Reject, 1),
                    ("step", Turn::Reject) => (Turn::Finish, 1),
                    ("step", Turn::Finish) => (Turn::Visit, 2),
                    _ => (phase, 1),
                };
                assert_eq!(pending(&m), Some(next));
                s.engine.resume_step(false);
                m.run_until_input(&mut s).unwrap()
            } else {
                result.unwrap()
            };
            assert_eq!(value, expected);
            assert!(m.frames.is_empty());
            assert_eq!(m.program.watermark(), mark);
        }
    }
}

// Disable *only* qualification in the reference arm. Exporting a debugger
// here would also change unrelated execution in the caller.
pub(super) fn ordinary_at_options(m: &mut Machine, ordinary: bool) {
    if ordinary && pending(m) == Some((Turn::Root, 0)) {
        let Some(Frame::Reconstruct(c)) = m.frames.last_mut() else {
            panic!("missing Options")
        };
        c.rewrite.as_mut().unwrap().domain = Domain::Other;
    }
}

#[test]
fn cancel_precedes_deadline_and_pause_before_a_leaf_can_complete() {
    for cancel in [true, false] {
        for (index, phase) in [(0, Turn::Visit), (1, Turn::Reject), (2, Turn::Finish)] {
            let mut reference = None;
            for ordinary in [true, false] {
                let mut s = session();
                s.eval_request("journal=0").unwrap();
                let ticket = s.request_cancel_handle();
                let (response, log) = observed(|| {
                    with_turn_observer(
                        Box::new(move |m, s| {
                            ordinary_at_options(m, ordinary);
                            if pending(m) == Some((phase, index)) {
                                s.vm_pause_handle().unwrap().request_pause();
                                s.eval_deadline = Some(Instant::now());
                                if cancel {
                                    ticket.cancel();
                                }
                            }
                            Ok(())
                        }),
                        || {
                            s.eval_request(&format!("WithCleanup[WithCleanup[{QUERY},journal=10*journal+1],journal=10*journal+2]"))
                        },
                    )
                });
                let response = response.unwrap();
                assert_eq!(log.len(), if ordinary { 0 } else { [1, 5, 9][index] });
                assert_eq!(
                    response.termination,
                    Some(if cancel {
                        EvalTerminationReason::Cancelled
                    } else {
                        EvalTerminationReason::TimeConstraint
                    })
                );
                let wait = s.eval_request("journal").unwrap_err();
                assert_eq!(wait.error, SessionRequestError::Paused);
                let next = s.resume_paused_vm_request(false).unwrap();
                let state = (response, wait, next);
                if ordinary {
                    reference = Some(state);
                } else {
                    assert_eq!(Some(state), reference);
                }
            }
        }
    }
}

#[test]
fn a_late_width_bound_decline_does_not_defer_a_queued_interrupt() {
    let target = Expr::call(
        system_expr("List"),
        (0..4095)
            .map(Expr::small_integer)
            .chain([Expr::string("last")])
            .collect(),
    );
    let mut s = session();
    let call = Expr::call(
        system_expr("Replace"),
        vec![
            target,
            s.lower_text("z->0").unwrap(),
            s.lower_text("{1}").unwrap(),
        ],
    );
    let ticket = s.request_cancel_handle();
    let mut last_poll = None;
    let (response, log) = observed(|| {
        with_turn_observer(
            Box::new(move |m, _| {
                if pending(m) == Some((Turn::Root, 0)) {
                    last_poll = Some(POLLS.get());
                } else if let Some(n) = last_poll.take() {
                    // Includes the last-child miss in qualification, not 4096 turns
                    // replayed ahead of the next interrupt load.
                    assert_eq!(POLLS.get(), n + 1);
                    ticket.cancel();
                }
                Ok(())
            }),
            || s.eval_expr_request(call),
        )
    });
    assert_eq!(
        response.unwrap().termination,
        Some(EvalTerminationReason::Cancelled)
    );
    assert!(log.is_empty());
}
