use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::test_builtins::{
    register_test_arithmetic_builtins, session_with_test_control_builtins,
};
use crate::runtime::vm::{
    control::tests::take_counts,
    frames::Frame,
    machine::{Machine, probe},
    oracle::events::{Event, Hooks},
    profile::Active,
};
use crate::runtime::{
    AttributeSet, BuiltinSpec, EvalTerminationReason, HoldAttribute, MemoryGrowthContract,
    MonitorScope, SessionRequestError, TraceEvent,
};

fn held(head: &str, fresh: Symbol) -> Expr {
    Expr::call(system_expr(head), vec![Expr::Atom(Atom::Symbol(fresh))])
}

fn release(s: &mut Session, value: Expr) -> Expr {
    s.evaluate(Expr::call(system_expr("ReleaseHold"), vec![value]))
        .unwrap()
}

// Stop after admission so late observations exercise completion, not compilation.
fn admitted(s: &mut Session) -> Machine {
    let Expr::Call { args, .. } = s.lower_text("Module[{x=7}, Sow[Hold[x]]]").unwrap() else {
        panic!()
    };
    let mut m = Machine::default();
    m.dispatch_prepared(s, Symbol::system("Module"), args, 0, &mut Active::default())
        .unwrap();
    assert!(
        matches!(m.frames.last(), Some(Frame::Code(c)) if m.program.blocks[c.block].template_tag.is_some())
    );
    take_counts();
    m
}

#[test]
fn template_comparison_respects_late_observers_and_revisions() {
    let _entry = NativeStackEntry::enter();
    for mode in [
        "plain", "profile", "lexical", "trace", "monitor", "meter", "deadline", "debugger",
        "turns", "revision",
    ] {
        let mut s = Session::new();
        let mut m = admitted(&mut s);
        let _lexical =
            (mode == "lexical").then(crate::runtime::profiling::tests::engine_support::enabled);
        match mode {
            "profile" => m.program.profile = Some(Box::default()),
            "trace" => {
                s.enable_tracing(true);
                m.program.tracing = true;
            }
            "monitor" => {
                s.push_accounted_monitor_scope(MonitorScope {
                    display_expr: system_expr("Null"),
                    evaluation_monitor: None,
                    step_monitor: None,
                    last_display: None,
                });
                s.monitor_callbacks_enabled = false;
            }
            "meter" => {
                s.current_memory_limit = Some(usize::MAX);
                s.note_accounting_arm();
            }
            "deadline" => {
                s.eval_deadline =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(60))
            }
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "revision" => s.set_attribute_set_for_symbol(
                Symbol::from_name("unrelated"),
                AttributeSet::from_hold(HoldAttribute::HoldAll),
            ),
            _ => (),
        }
        let fresh = s.module_activations[0].gensyms[0];
        let value = if mode == "turns" {
            probe::with_turn_observer(Box::new(|_, _| Ok(())), || m.run_until_input(&mut s))
        } else {
            m.run_until_input(&mut s)
        }
        .unwrap();
        assert_eq!(value, held("Hold", fresh), "{mode}");
        let counts = take_counts();
        if mode == "plain" {
            assert_eq!(counts, (0, 1, 1));
        } else {
            // Extra stack/trace projections can also instantiate this source.
            assert!(matches!(counts, (3.., 0, 0)), "{mode}: {counts:?}");
        }
        if mode == "trace" {
            let source = Expr::call(system_expr("Sow"), vec![value.clone()]);
            assert!(s.trace().iter().any(|event| matches!(
                event, TraceEvent::EvaluationPass { before, after }
                if before == &source && after == &value
            )));
        }
    }
}

#[test]
fn template_comparison_keeps_handler_observations_and_rewrites() {
    thread_local! { static HANDLERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new();
    let mut m = admitted(&mut s);
    HANDLERS.take();
    let value = s
        .with_vm_events(
            Symbol::system("Hold"),
            Hooks {
                inspect: |_, _, event| {
                    if matches!(event, Event::NativeHandler) {
                        HANDLERS.set(HANDLERS.get() + 1)
                    }
                },
                issue: None,
            },
            |s| m.run_until_input(s),
        )
        .unwrap();
    assert_eq!(HANDLERS.take(), 1);
    assert_eq!(take_counts(), (3, 0, 0));
    assert_eq!(release(&mut s, value), Expr::small_integer(7));

    s.eval_request("Unprotect[Hold]").unwrap();
    s.eval_request("Hold[z_] := HoldComplete[z]").unwrap();
    let mut m = admitted(&mut s);
    let fresh = s.module_activations[0].gensyms[0];
    assert_eq!(
        m.run_until_input(&mut s).unwrap(),
        held("HoldComplete", fresh)
    );
    assert_eq!(take_counts(), (0, 0, 2), "both answers changed");
}

#[test]
fn template_comparison_charges_the_changed_root_unless_delegated() {
    let _entry = NativeStackEntry::enter();
    for delegated in [false, true] {
        let mut s = Session::new();
        s.set_evaluation_pass_limit(2);
        let mut m = admitted(&mut s);
        let Some(Frame::Code(code)) = m.frames.last_mut() else {
            panic!()
        };
        code.passes = 2;
        code.delegated = delegated;
        let result = m.run_until_input(&mut s);
        if delegated {
            assert!(result.is_ok(), "{result:?}");
        } else {
            assert!(matches!(
                result,
                Err(EvalError::EvaluationPassLimitExceeded { limit: 2 })
            ));
        }
        assert_eq!(take_counts(), (0, 1, 1));
        assert!(s.module_activations.is_empty());
    }
}

#[test]
fn template_comparison_declines_reentrant_evaluation() {
    const BODY: &str = "Module[{x=11}, Sow[Hold[x]]]";
    let mut s = Session::new();
    s.register_builtin(BuiltinSpec::ordinary(
        "ReenterTemplate",
        "",
        |s, _, _| s.evaluate(s.lower_text(BODY).unwrap()),
        MemoryGrowthContract::Delegated,
    ));
    take_counts();
    let ordinary = s.eval_request(BODY).unwrap().value;
    assert_eq!(take_counts(), (0, 1, 1));
    let nested = s.eval_request("ReenterTemplate[]").unwrap().value;
    assert!(matches!(take_counts(), (3.., 0, 0)));
    assert_ne!(ordinary, nested);
    for held in [ordinary, nested] {
        assert_eq!(release(&mut s, held), Expr::small_integer(11));
    }
}

#[test]
fn template_comparison_declines_shadowing_multiple_locals_and_escapes() {
    let mut s = Session::new();
    for (source, value) in [
        ("Module[{x=1}, Module[{x=2}, Sow[Hold[x]]]]", 2),
        ("Module[{x=3,y=4}, Sow[Hold[x]]]", 3),
        ("Module[{x=5}, Sow[Hold[Evaluate[x]]]]", 5),
        ("Module[{x=6}, Sow[Hold[Unevaluated[x]]]]", 6),
        ("Module[{x=7}, Sow[Hold[Sequence[x]]]]", 7),
    ] {
        take_counts();
        let held = s.eval_request(source).unwrap().value;
        let (_, equal, changed) = take_counts();
        assert_eq!((equal, changed), (0, 0), "{source}");
        assert_eq!(
            release(&mut s, held),
            Expr::small_integer(value),
            "{source}"
        );
    }
}

#[test]
fn template_comparison_never_crosses_a_suspended_definition_or_abandonment() {
    for action in ["resume", "cancel", "revoke"] {
        let mut s = session_with_test_control_builtins();
        register_test_arithmetic_builtins(&mut s);
        s.eval_request(
            r#"n=0; cleanup=0; Unprotect[Hold];
            Hold[z_] := (n=n+1; InputString["one"]; InputString["two"]; HoldComplete[z])"#,
        )
        .unwrap();
        take_counts();
        let first = s
            .eval_request("WithCleanup[Module[{x=23},Sow[Hold[x]]],cleanup=cleanup+1]")
            .unwrap_err();
        assert!(
            matches!(first.error, SessionRequestError::InputRequired { request } if request.prompt == "one")
        );
        let fresh = s.module_activations[0].gensyms[0];
        let second = s.resume_eval_request_with_input("first").unwrap_err();
        assert!(
            matches!(second.error, SessionRequestError::InputRequired { request } if request.prompt == "two")
        );
        assert_eq!(s.pending_vm_return_slots(), 1);
        // Publishing the paused caller can itself instantiate held source.
        take_counts();
        match action {
            "cancel" => {
                s.request_cancel_handle().cancel();
                let done = s.resume_eval_request_with_input("second").unwrap();
                assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            }
            "revoke" => {
                s.set_attribute_set_for_symbol(Symbol::system("Hold"), AttributeSet::empty());
                let err = s.resume_eval_request_with_input("second").unwrap_err();
                assert!(
                    matches!(err.error, SessionRequestError::Other {message} if message.contains("stale VM argument preparation"))
                );
            }
            _ => {
                let value = s.resume_eval_request_with_input("second").unwrap().value;
                assert_eq!(value, held("HoldComplete", fresh));
                assert_eq!(take_counts(), (3, 0, 0));
                assert_eq!(release(&mut s, value), Expr::small_integer(23));
            }
        }
        assert!(s.module_activations.is_empty());
        assert!(s.pending_suspension_generation().is_none());
        assert_eq!(
            s.eval_request("{n,cleanup}").unwrap().value,
            s.lower_text("{1,1}").unwrap(),
            "{action}"
        );
    }
}
