use super::*;
use crate::runtime::test_builtins::register_test_arithmetic_builtins;
use crate::runtime::vm::{bytecode::Program, machine::Machine, machine::probe::POLL_HOOK};

#[test]
fn bound_hits_do_not_enlarge_the_owned_scan_result() {
    assert_eq!(
        size_of::<Option<Next<'_>>>(),
        size_of::<Option<(Candidate, Expr)>>()
    );
}

#[test]
fn current_subvalue_hits_bind_once_and_still_deliver_a_boolean() {
    for upvalues in [false, true] {
        let mut s = session_with_test_control_builtins();
        register_test_arithmetic_builtins(&mut s);
        if upvalues {
            s.eval_request("tag /: other[tag] := unused").unwrap();
        }
        s.eval_request("f[3][x_Integer] := x + 1").unwrap();
        // Calibrate both probes on the same hit with ordinary matcher turns.
        for traced in [true, false] {
            s.enable_tracing(traced);
            SUBVALUE_CLONES.take();
            probe::reset_transitions();
            let result = s.eval_request("f[3][7]").unwrap();
            assert_eq!(result.value, Expr::small_integer(8));
            assert_eq!(probe::in_place_booleans(), 1);
            assert_eq!(SUBVALUE_CLONES.take(), usize::from(traced));
            assert_eq!(probe::in_place_leaves(), if traced { 3 } else { 0 });
            assert_eq!(
                result
                    .trace
                    .iter()
                    .filter(|e| matches!(
                        e,
                        TraceEvent::RuleApplied {
                            source: RuleApplicationSource::SubValue,
                            ..
                        }
                    ))
                    .count(),
                usize::from(traced)
            );
        }
        let miss = r#"f[3]["a"]"#;
        assert_eq!(
            s.eval_request(miss).unwrap().value,
            s.lower_text(miss).unwrap()
        );
        assert_eq!(SUBVALUE_CLONES.take(), 0);
    }
}

#[test]
fn live_lookup_orders_tags_nested_heads_defaults_and_typed_survivors() {
    let mut s = session_with_test_control_builtins();
    s.eval_request(
        "tag /: f[1][tag] := tagged; f[1][x_] := generic[x]; f[1][x_Integer] := typed[x]; \
         f[2][x_] := shadowed; f[2] := redirect; redirect[x_] := down[x]; \
         Default[d] = 7; Default[d,1] = 9; d[x_.] := x",
    )
    .unwrap();
    SUBVALUE_CLONES.take();
    let result = s
        .eval_request("{f[1][tag], f[1][a], f[1][Default[d,1]], f[1][d[]], f[2][8]}")
        .unwrap();
    assert_eq!(
        result.value.to_string(),
        "List[tagged, generic[a], typed[7], typed[9], down[8]]"
    );
    assert!(result.messages.is_empty());
    assert_eq!(SUBVALUE_CLONES.take(), 0);
}

#[test]
fn only_small_two_level_single_leaf_hits_skip_the_owned_matcher() {
    let mut s = session_with_test_control_builtins();
    s.eval_request(
        "SetAttributes[ordered,Orderless]; SetAttributes[one,OneIdentity]; \
         ordered[a_Symbol,b_Integer][c_] := {a,b,c}; promote[1][one[x_]] := x; \
         pack[x_,y_][x_,z_,w_] := {w,z,x,y}; wide[x_,y_][x_,z_,w_,v_] := v; \
         deep[x_][y_][z_] := {z,x,y}; nested[h[x_]][y_] := {x,y}; \
         seq[1][x__] := {x}; test[2][x_?accept] := x; accept[x_] := True",
    )
    .unwrap();
    for (call, expected, clones) in [
        ("ordered[1,a][2]", "{a,1,2}", 1),
        // The fixed-arity nested miss precedes OneIdentity promotion.
        ("promote[1][7]", "promote[1][7]", 0),
        ("promote[1][one[7]]", "7", 1),
        ("wide[1,a][1,2,3,4]", "4", 1),
        ("deep[1][2][3]", "{3,1,2}", 1),
        ("nested[h[2]][1]", "{2,1}", 1),
        ("seq[1][3,4]", "{3,4}", 1),
        ("test[2][9]", "9", 1),
        ("pack[1,a][2,3,4]", "pack[1,a][2,3,4]", 0),
        ("pack[1,a][1,3,4]", "{4,3,1,a}", 0),
    ] {
        SUBVALUE_CLONES.take();
        let result = s.eval_request(call).unwrap();
        assert_eq!(result.value, s.lower_text(expected).unwrap(), "{call}");
        assert!(result.messages.is_empty());
        assert_eq!(SUBVALUE_CLONES.take(), clones, "{call}");
    }
    // The raw-lhs stale-revision prefilter is a miss proof only.
    s.eval_request("SetAttributes[bump,HoldFirst]").unwrap();
    SUBVALUE_CLONES.take();
    let result = s.eval_request("pack[1,a][1,3,4]").unwrap();
    assert_eq!(result.value.to_string(), "List[4, 3, 1, a]");
    assert_eq!(SUBVALUE_CLONES.take(), 1);
}

#[test]
fn a_selected_hit_keeps_argument_effects_and_the_suspended_rhs_once() {
    let mut s = session_with_test_control_builtins();
    s.eval_request(r#"f[x_Integer][y_] := (Sow[x]; {InputString["rhs"],y,x})"#)
        .unwrap();
    SUBVALUE_CLONES.take();
    let wait = s
        .eval_request("Reap[f[(Sow[1];7)][(Sow[2];8)]]")
        .unwrap_err();
    assert!(
        matches!(wait.error,SessionRequestError::InputRequired { request } if request.prompt == "rhs")
    );
    assert_eq!(SUBVALUE_CLONES.take(), 0);
    assert_eq!(s.pending_vm_return_slots(), 1);
    let done = s.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(s.pending_vm_return_slots(), 0);
    assert_eq!(
        done.value,
        s.lower_text(r#"{{"ok",8,7},{{1,2,7}}}"#).unwrap()
    );
    assert!(done.messages.is_empty());
    assert!(s.reap_scopes.is_empty());
}

#[test]
fn profiled_hit_closes_the_match_before_the_rhs_wait() {
    let mut s = Session::new();
    s.eval_request(r#"f[1][x_Integer] := {InputString["body"],x}"#)
        .unwrap();
    let _enabled = test_support::enabled();
    let matcher = AggregateKey::Runtime {
        phase: "sub_values.compiled_matcher",
        source: None,
    };
    let selected = AggregateKey::Definition {
        kind: "sub_value_rhs_eval",
        symbol: Symbol::new("Global`", "f"),
        index: 0,
    };
    SUBVALUE_CLONES.take();
    let wait = s.eval_request("f[1][9]").unwrap_err();
    assert!(
        matches!(wait.error,SessionRequestError::InputRequired { request } if request.prompt == "body")
    );
    assert_eq!(SUBVALUE_CLONES.take(), 1);
    assert_eq!((counts(matcher).ok, counts(matcher).open), (1, 0));
    assert_eq!(counts(selected).open, 1);
    let done = s.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(done.value, s.lower_text(r#"{"ok",9}"#).unwrap());
    assert_eq!(counts(matcher).ok, 1);
    assert_eq!(counts(selected).some, 1);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn suspended_guard_decline_does_not_leak_bindings_or_replay_operands() {
    let mut s = session_with_test_control_builtins();
    s.eval_request(
        r#"f[1][x_] := first /; (Sow[x]; InputString["guard"]; False);
                       f[1][y_] := (Sow[3]; {x,y})"#,
    )
    .unwrap();
    SUBVALUE_CLONES.take();
    let wait = s.eval_request("Reap[f[1][(Sow[1];2)]]").unwrap_err();
    assert!(
        matches!(wait.error,SessionRequestError::InputRequired { request } if request.prompt == "guard")
    );
    assert_eq!(SUBVALUE_CLONES.take(), 1);
    let done = s.resume_eval_request_with_input("no").unwrap();
    assert_eq!(done.value, s.lower_text("{{x,2},{{1,2,3}}}").unwrap());
    assert_eq!(SUBVALUE_CLONES.take(), 1, "retain the used binding table");
}

fn cursor(s: &mut Session, call: &str) -> Reconstruction {
    let Expr::Call { head, args } = s.lower_text(call).unwrap() else {
        panic!()
    };
    Reconstruction::definitions(s, head.into_owned(), args, 1, None)
}

#[test]
fn late_observers_require_owned_match_work() {
    for mode in [
        "program trace",
        "program profile",
        "session trace",
        "debugger",
        "monitor",
        "meter",
        "deadline",
        "host timeout",
        "lexical",
        "pass limit",
        "turns",
        "vm events",
        "plain",
    ] {
        let mut s = Session::new();
        s.eval_request("f[2][x_] := x").unwrap();
        let mut r = cursor(&mut s, "f[2][7]");
        let mut p = Program::default();
        let deadline = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        let _lexical = (mode == "lexical").then(profiling::tests::engine_support::enabled);
        match mode {
            "program trace" => p.tracing = true,
            "program profile" => p.profile = Some(Box::default()),
            "session trace" => s.enable_tracing(true),
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "monitor" => s.monitor_scopes.push(MonitorScope {
                display_expr: system_expr("Null"),
                evaluation_monitor: None,
                step_monitor: None,
                last_display: None,
            }),
            "meter" => s.current_memory_limit = Some(usize::MAX),
            "deadline" => s.current_time_deadline = deadline,
            "host timeout" => s.eval_deadline = deadline,
            "pass limit" => s.set_evaluation_pass_limit(1),
            _ => (),
        }
        let mut values = vec![Expr::small_integer(81)];
        SUBVALUE_CLONES.take();
        let mut run = |s: &mut Session| r.advance(s, &mut values, &p);
        match mode {
            "turns" => crate::runtime::vm::machine::probe::with_turn_observer(
                Box::new(|_, _| Ok(())),
                || run(&mut s),
            ),
            "vm events" => s.with_vm_events(
                Symbol::system("Hold"),
                crate::runtime::vm::oracle::events::Hooks {
                    inspect: |_, _, _| (),
                    issue: None,
                },
                run,
            ),
            _ => run(&mut s),
        }
        .unwrap();
        assert_eq!(
            SUBVALUE_CLONES.take(),
            usize::from(mode != "plain"),
            "{mode}"
        );
        assert_eq!(
            matches!(r.work.last(), Some(Work::Match(_))),
            mode != "plain",
            "{mode}"
        );
        assert_eq!(values, [Expr::small_integer(81)]);
    }
}

#[test]
fn checked_match_polls_reach_the_same_boolean_slot_and_capacity() {
    use crate::runtime::vm::{frames::Frame, machine::probe::run_to_boundary};
    thread_local! { static REMAINING: Cell<usize> = const { Cell::new(0) }; }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            POLL_HOOK.set(None);
        }
    }
    let _stack = native_stack_guard::NativeStackEntry::enter();
    // Two calls and the base head, one turn per exact/blank child,
    // two more for each Named (node and bind). Check every cancel point.
    for (lhs, call, turns) in [
        ("f[][x_]", "f[][3]", 6),
        ("f[3][x_Integer]", "f[3][7]", 7),
        ("f[x_,a_][x_,b_,c_]", "f[1,a][1,b,c]", 18),
    ] {
        let mut ordinary = None;
        for observed in [true, false] {
            for point in 1..=turns + 1 {
                let mut s = Session::new();
                s.eval_request(&format!("{lhs} := x")).unwrap();
                let _debugger = observed.then(|| s.vm_pause_handle().unwrap());
                let _ticket = s.request_cancel_handle();
                s.activate_pending_accepted_request().unwrap();
                s.begin_top_level_interrupt_budget();
                let mut m = Machine::default();
                m.values.push(Expr::small_integer(81));
                m.push_frame(Frame::Reconstruct(Box::new(cursor(&mut s, call))));
                SUBVALUE_CLONES.take();
                // One Scan poll first. The last stop is immediately before
                // Boolean delivery, before unwind removes the frame.
                REMAINING.set(1 + point);
                assert!(POLL_HOOK.get().is_none());
                let _restore = Restore;
                POLL_HOOK.set(Some(|s| {
                    REMAINING.set(REMAINING.get() - 1);
                    if REMAINING.get() == 0 {
                        s.request_cancel_handle().cancel();
                    }
                }));
                let stopped = run_to_boundary(&mut m, &mut s, &mut Default::default());
                assert!(
                    matches!(stopped, Err(EvalError::Cancelled)),
                    "{call} {point}"
                );
                assert_eq!(m.values, [Expr::small_integer(81)]);
                assert_eq!(REMAINING.get(), 0);
                assert_eq!(SUBVALUE_CLONES.take(), usize::from(observed));
                if point == turns + 1 {
                    let Some(Frame::Reconstruct(r)) = m.frames.last() else {
                        panic!()
                    };
                    assert!(matches!(
                        r.work.as_slice(),
                        [Work::Matched(_), Work::Boolean]
                    ));
                    let state = (
                        m.payload_bytes(),
                        r.work.capacity(),
                        r.bindings.capacity(),
                        r.bindings.clone(),
                    );
                    if observed {
                        ordinary = Some(state);
                    } else {
                        assert_eq!(ordinary, Some(state), "{call}");
                    }
                }
            }
        }
    }
}
