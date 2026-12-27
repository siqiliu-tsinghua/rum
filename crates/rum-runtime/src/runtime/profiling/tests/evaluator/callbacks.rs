use super::LP660_NESTED;
use super::support::{
    lp657_quiescent, lp657_reset_root, lp657_session, lp658_assert_probe_record,
    lp660_resume_terminal, lp660_session,
};
use crate::runtime::profiling::logical::{AggregateKey, Policy, segments, test_support};
use crate::runtime::{BuiltinSpec, EvalError, Expr, MemoryGrowthContract, Session, SharedArgs};
use std::sync::{Arc, atomic::Ordering};

fn lp658_nested_rollover_handler(
    s: &mut Session,
    _: &Expr,
    _: &SharedArgs,
) -> Result<Expr, EvalError> {
    let before = Arc::clone(&s.request_interrupt_control.borrow());
    let expr = s
        .lower_request("WithCleanup[InputString[\"nested-rollover\"],LpProbeRollover[]]")
        .unwrap()
        .expr;
    assert!(matches!(
        s.evaluate(expr),
        Err(EvalError::InputRequired { .. })
    ));
    s.abandon_pending_suspension(
        crate::runtime::suspension::AbandonReason::HelperBestEffortDiscard,
    );
    assert!(!Arc::ptr_eq(&before, &s.request_interrupt_control.borrow()));
    lp657_reset_root(s, "nested-rollover-propagated-to-outer");
    Ok(Expr::small_integer(1))
}

#[test]
fn lp658_nested_same_session_rollover() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "LpNestedRollover",
        "Disposable nested execution guard rollover.",
        lp658_nested_rollover_handler,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert_eq!(
        s.eval_text("LpNestedRollover[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp658_assert_probe_record();
}

fn lp658_observe_deferred_compound(
    s: &mut Session,
    _: &Expr,
    _: &SharedArgs,
) -> Result<Expr, EvalError> {
    super::PHASE_LIFO.with_borrow(|stack| {
        let records: Vec<_> = stack.iter()
            .filter(|entry| entry.key == super::PhaseKey::CompoundItemEvaluate)
            .filter_map(|entry| entry.call.as_ref())
            .filter_map(|call| call.inner.epoch.inspect(call.inner.record).map(|record| (call, record)))
            .collect();
        assert_eq!(records.len(), 1, "exactly the post-reset compound item is live");
        let (call, (owner, parent, policy)) = &records[0];
        let key = call.inner.epoch.path(call.inner.record).unwrap().key;
        assert_eq!(key, AggregateKey::Runtime { phase: "compound.item.evaluate", source: None });
        assert!(Arc::ptr_eq(&owner.control, &s.request_interrupt_control.borrow()));
        assert_eq!(owner.generation, s.request_interrupt_control.borrow().logical_generation());
        assert_eq!(*parent, None);
        assert_eq!(*policy, Policy::Expr);
        assert!(owner.root > 0);
        eprintln!("LP658 DEFERRED RECORD key={key:?} calls=1 owner=session generation={} root={} parent=None policy=Expr", owner.generation, owner.root);
    });
    Ok(Expr::small_integer(1))
}

#[test]
fn lp658_deferred_exact_record() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "RumProfileReset",
        "Actual reset.",
        |s, _, args| s.eval_rum_profile_reset(args.as_ref()),
        MemoryGrowthContract::NonAmplifying,
    ));
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "LpObserveDeferred",
        "Observe the real compound phase.",
        lp658_observe_deferred_compound,
        MemoryGrowthContract::NonAmplifying,
    ));
    {
        let _publication = crate::runtime::profiling::lease::publish()
            .expect("STOP: lease holder must publish profiling flags");
        crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
    };
    assert_eq!(
        s.eval_text("RumProfileReset[];LpObserveDeferred[]")
            .unwrap()
            .value,
        Expr::small_integer(1)
    );
    let key = AggregateKey::Runtime {
        phase: "compound.item.evaluate",
        source: None,
    };
    let rows = test_support::epoch().rows();
    let c = rows.iter().find(|(actual, _)| *actual == key).unwrap().1;
    assert_eq!((c.calls, c.ok, c.err, c.abandoned, c.open), (1, 1, 0, 0, 0));
    lp657_quiescent();
    eprintln!(
        "LP658 DEFERRED TERMINAL: PASS key=compound.item.evaluate source=None calls=1 ok=1 err=0 abandoned=0 open=0 faults=0"
    );
}

#[test]
fn lp660_combined_a_deferred_reset_nested_free() {
    let _enabled = test_support::enabled();
    let mut s = lp660_session();
    {
        let _publication = crate::runtime::profiling::lease::publish()
            .expect("STOP: lease holder must publish profiling flags");
        crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
    };
    assert_eq!(
        s.eval_text("Lp660DeferredNested[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
    eprintln!(
        "LP660 COMBINED a: PASS deferred/reset/nested-other/free owner=outer calls=2 ok=2 err=0 abandoned=0 open=0 faults=0"
    );
}

fn lp660_handoff(deferred: bool) {
    let enabled = test_support::enabled();
    let mut s = lp660_session();
    if deferred {
        {
            let _publication = crate::runtime::profiling::lease::publish()
                .expect("STOP: lease holder must publish profiling flags");
            crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
        };
    }
    assert!(
        s.eval_request("Lp660ResetSuspend[];Lp660Observe[]")
            .is_err()
    );
    let control = Arc::clone(&s.request_interrupt_control.borrow());
    assert!(segments::owner(&control).is_none());
    let lease = enabled.lease();
    std::thread::scope(|threads| {
        threads
            .spawn(move || {
                lease.allow_current_thread();
                assert!(segments::owner(&control).is_none());
                assert!(Arc::ptr_eq(&control, &s.request_interrupt_control.borrow()));
                assert_eq!(
                    s.resume_eval_request_with_input("reply").unwrap().value,
                    Expr::small_integer(1)
                );
                lp660_resume_terminal(if deferred {
                    "c-deferred-reset-suspend-handoff"
                } else {
                    "b-reset-suspend-handoff"
                });
                // A subsequent, different session observes only its own entry control.
                let mut next = lp657_session();
                assert_eq!(
                    next.eval_text("LpProbeRoot[]").unwrap().value,
                    Expr::small_integer(1)
                );
                lp657_quiescent();
            })
            .join()
            .unwrap();
    });
}

#[test]
fn lp660_combined_b_reset_suspend_handoff() {
    lp660_handoff(false);
}

#[test]
fn lp660_combined_c_deferred_reset_suspend_handoff() {
    lp660_handoff(true);
}

#[test]
fn lp660_combined_d_nested_other_session_resume() {
    let _enabled = test_support::enabled();
    let mut nested = lp660_session();
    {
        let _publication = crate::runtime::profiling::lease::publish()
            .expect("STOP: lease holder must publish profiling flags");
        crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
    };
    assert!(
        nested
            .eval_request("Lp660ResetSuspend[];Lp660Observe[]")
            .is_err()
    );
    LP660_NESTED.with_borrow_mut(|cell| *cell = Some(nested));
    let mut outer = lp660_session();
    assert_eq!(
        outer.eval_text("Lp660NestedResume[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
    eprintln!(
        "LP660 COMBINED d: PASS nested-other-resume owner=inner restored=outer function.calls=2 function.ok=2 err=0 abandoned=0 open=0 faults=0"
    );
}
