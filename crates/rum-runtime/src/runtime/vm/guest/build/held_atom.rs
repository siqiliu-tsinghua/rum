use super::*;
use crate::runtime::test_builtins::{
    register_test_arithmetic_builtins, session_with_test_control_builtins,
};
use crate::runtime::vm::oracle::events::{Event, Hooks};
use crate::runtime::{
    BuiltinSpec, CapabilityPolicy, HoldAttribute, MemoryGrowthContract, SessionRequestError,
    TraceEvent,
};
use std::cell::Cell;

thread_local! {
    static IMMEDIATE: Cell<usize> = const { Cell::new(0) };
    static PACKED: Cell<usize> = const { Cell::new(0) };
    static HANDLERS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn note(name: Symbol, immediate: bool) {
    if name.is_system_name("Hold") {
        let count = if immediate { &IMMEDIATE } else { &PACKED };
        count.set(count.get() + 1);
    }
}

fn counts() -> (usize, usize) {
    (IMMEDIATE.take(), PACKED.take())
}

fn list(expr: &Expr) -> &[Expr] {
    call_items_with_head(expr, &system_expr("List")).unwrap()
}

#[test]
fn retained_batches_hold_distinct_live_symbols_across_the_watermark() {
    let mut s = session_with_test_control_builtins();
    s.eval_request("TagSetDelayed[other, Hold[other], 77]")
        .unwrap();
    assert!(s.has_up_value_definitions);
    // Cross on the last exit: both the stored first batch and the second
    // Reap's still-open bucket must keep their definitions live.
    let step = s.gensym_gc_watermark;
    s.gensym_gc_watermark = 4;
    let mut symbols = std::collections::HashSet::new();
    for (root, n, sweeps) in [("firstBatch", 1, 0), ("secondBatch", 2, 1)] {
        let source = format!("{root} = Reap[Do[Module[{{x = {n}}}, Sow[Hold[x]]], {{2}}]]");
        counts();
        let batch = s.eval_request(&source).unwrap().value;
        let builds = counts();
        assert_eq!(s.gensym_gc_sweep_count, sweeps);
        let [body, groups] = list(&batch) else {
            panic!()
        };
        assert_eq!(body, &system_expr("Null"));
        let [bucket] = list(groups) else { panic!() };
        assert_eq!(list(bucket).len(), 2);
        for held in list(bucket) {
            let [Expr::Atom(Atom::Symbol(fresh))] =
                call_items_with_head(held, &system_expr("Hold")).unwrap()
            else {
                panic!("expected a held local: {held}")
            };
            assert!(symbols.insert(*fresh));
            assert!(s.gc_candidate_gensyms.contains(fresh));
            let release = Expr::call(system_expr("ReleaseHold"), vec![held.clone()]);
            assert_eq!(s.evaluate(release).unwrap(), Expr::small_integer(n));
        }
        assert_eq!(builds, (2, 0), "immediate, packed for {source}");
    }
    assert_eq!(s.gensym_gc_watermark, 4usize.saturating_add(step));
    assert_eq!(s.retained_candidate_definition_count(), 4);
    s.eval_request("ClearAll[firstBatch,secondBatch]").unwrap();
    s.collect_and_sweep_dead_gensyms(&[]);
    assert_eq!(s.gc_candidate_gensym_count(), 0);
    assert!(symbols.iter().all(|smb| !s.definitions.contains_key(smb)));
}

#[test]
fn only_one_raw_atom_avoids_packing_and_still_issues_the_installed_handler() {
    let mut s = Session::new();
    s.eval_request("x=7").unwrap();
    for (raw, expected, builds) in [
        ("x", "x", (1, 0)),
        ("1", "1", (1, 0)),
        ("Nothing", "Nothing", (1, 0)),
        ("Evaluate[x]", "7", (0, 1)),
        ("Unevaluated[x]", "x", (0, 1)),
        ("Sequence[x,y]", "x,y", (0, 1)),
        ("InputString[]", "InputString[]", (0, 1)),
        ("x,y", "x,y", (0, 1)),
        ("", "", (0, 1)),
    ] {
        counts();
        HANDLERS.take();
        let result = s
            .with_vm_events(
                Symbol::system("Hold"),
                Hooks {
                    inspect: |_, _, event| {
                        if matches!(event, Event::NativeHandler) {
                            HANDLERS.set(HANDLERS.get() + 1);
                        }
                    },
                    issue: None,
                },
                |s| s.eval_request(&format!("Sow[Hold[{raw}]]")),
            )
            .unwrap();
        assert!(result.messages.is_empty());
        assert_eq!(
            result.value,
            s.lower_text(&format!("Hold[{expected}]")).unwrap(),
            "{raw}"
        );
        assert_eq!(HANDLERS.take(), 1, "{raw}");
        assert_eq!(counts(), builds, "{raw}");
    }
}

#[test]
fn live_upvalues_attributes_and_head_identity_bound_the_immediate_path() {
    let mut s = Session::new();
    counts();
    let plain = s.eval_request("Sow[Hold[t]]").unwrap().value;
    assert_eq!(plain, s.lower_text("Hold[t]").unwrap());
    assert_eq!(counts(), (1, 0));
    s.eval_request("TagSetDelayed[t, Hold[t], 81]").unwrap();
    counts();
    assert_eq!(
        s.eval_request("Sow[Hold[t]]").unwrap().value,
        Expr::small_integer(81)
    );
    assert_eq!(counts(), (0, 1));

    let hold = Symbol::system("Hold");
    let other = Symbol::with_identity("System`", "Hold", 71);
    s.set_attribute_set_for_symbol(other, s.attribute_set_for_symbol(&hold));
    let held = Expr::call(Expr::Atom(Atom::Symbol(other)), vec![Expr::symbol("a")]);
    let call = Expr::call(system_expr("Sow"), vec![held.clone()]);
    assert_eq!(s.evaluate(call).unwrap(), held);
    assert!(matches!(counts(), (0, 1..)));

    s.set_attribute_set_for_symbol(hold, AttributeSet::from_hold(HoldAttribute::HoldAll));
    assert_eq!(
        s.eval_request("Sow[Hold[a]]").unwrap().value,
        s.lower_text("Hold[a]").unwrap()
    );
    assert!(matches!(counts(), (0, 1..)));
    s.set_attribute_set_for_symbol(hold, AttributeSet::empty());
    assert_eq!(
        s.eval_request("Sow[Hold[a=9]]").unwrap().value,
        s.lower_text("Hold[9]").unwrap()
    );
    assert_eq!(s.eval_request("a").unwrap().value, Expr::small_integer(9));
    assert!(matches!(counts(), (0, 1..)));
}

#[test]
fn a_guarded_hold_can_park_before_sowing_or_lose_its_binding() {
    for revoke in [false, true] {
        let mut s = session_with_test_control_builtins();
        register_test_arithmetic_builtins(&mut s);
        s.eval_request(
            r#"n=0; Unprotect[Hold];
            Hold[z_] /; (n=n+1; MatchQ[InputString["guard"],"hit"]) := (Sow[2]; 8);
            Protect[Hold]"#,
        )
        .unwrap();
        assert_eq!(
            s.attribute_set_for_symbol(&Symbol::system("Hold")),
            AttributeSet::from_hold(HoldAttribute::HoldAll).with(Attribute::Protected)
        );
        counts();
        let wait = s
            .eval_request("Reap[Module[{x=(Sow[1];7)}, Sow[Hold[x]]]]")
            .unwrap_err();
        assert!(
            matches!(wait.error, SessionRequestError::InputRequired { request } if request.prompt == "guard")
        );
        assert_eq!(counts(), (0, 1));
        if revoke {
            s.register_builtin(BuiltinSpec::ordinary_with_hold(
                "Hold",
                "",
                HoldAttribute::HoldAll,
                |_, _, _| panic!("replacement issued"),
                MemoryGrowthContract::NonAmplifying,
            ));
            let failure = s.resume_eval_request_with_input("miss").unwrap_err();
            assert!(
                matches!(failure.error, SessionRequestError::Other {message} if message.contains("stale VM binding for Hold"))
            );
        } else {
            let result = s.resume_eval_request_with_input("hit").unwrap();
            assert_eq!(result.value, s.lower_text("{8,{{1,2,8}}}").unwrap());
        }
        assert!(s.module_activations.is_empty());
        assert!(s.reap_scopes.is_empty());
        assert_eq!(s.eval_request("n").unwrap().value, Expr::small_integer(1));
    }
}

#[test]
fn a_debugger_stop_preserves_the_source_and_ordinary_build() {
    let mut s = Session::new();
    s.enable_tracing(true);
    s.vm_pause_handle().unwrap().request_pause();
    counts();
    let wait = s.eval_request("Sow[Hold[x]]").unwrap_err();
    assert_eq!(wait.error, SessionRequestError::Paused);
    assert_eq!(counts(), (0, 0));
    let result = s.resume_paused_vm_request(false).unwrap();
    let call = s.lower_text("Sow[Hold[x]]").unwrap();
    let literal = s.lower_text("Hold[x]").unwrap();
    assert_eq!(result.value, literal);
    assert!(result.trace.iter().any(|event| matches!(
        event, TraceEvent::EvaluationPass { before, after }
        if *before == call && *after == literal
    )));
    assert_eq!(counts(), (0, 1));
}

#[test]
fn accounting_and_profiling_keep_the_full_build() {
    for metered in [true, false] {
        let mut s = Session::new();
        let _profile = (!metered).then(crate::runtime::profiling::tests::engine_support::enabled);
        if metered {
            s.resource_limits.eval_memory_limit = Some(usize::MAX);
        }
        counts();
        let wait = s.eval_request("{Sow[Hold[x]],InputString[]}").unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { .. }
        ));
        assert_eq!(counts(), (0, 1), "metered={metered}");
        if metered {
            s.assert_maintained_memory_accounting();
        }
        let value = s.resume_eval_request_with_input("ok").unwrap().value;
        assert_eq!(value, s.lower_text(r#"{Hold[x],"ok"}"#).unwrap());
    }
}

#[test]
fn immediate_build_still_checks_capability() {
    let mut s = Session::new();
    counts();
    s.set_capability_policy(CapabilityPolicy::allow([]));
    let denied = s.eval_request("Hold[x]").unwrap();
    assert_eq!(denied.value, system_expr("$Failed"));
    assert_eq!(denied.messages.len(), 1);
    assert_eq!(denied.messages[0].tag, "sandbox");
    assert_eq!(counts(), (1, 0));
}
