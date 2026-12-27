use super::support::{
    lp657_quiescent, lp657_reset_root, lp657_session, lp660_resume_terminal, lp660_session,
};
use crate::runtime::profiling::logical::{AggregateKey, Call, Outcome, Policy, test_support};
use crate::runtime::{BuiltinSpec, EvalError, Expr, MemoryGrowthContract, Session, SharedArgs};
use std::sync::{Arc, atomic::Ordering};

// Brief 664: a pending context must not retain its control across rollover.
fn lp664_carrier_observe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    lp657_reset_root(s, "carrier-rollover-handoff-reset-private-resume");
    eprintln!(
        "LP664 CARRIER RECORD: PASS free-start=current-session after rollover, handoff, profile reset and private resume"
    );
    Ok(Expr::small_integer(1))
}

#[test]
fn lp664_carrier_rollover_handoff_reset_private_resume() {
    let enabled = test_support::enabled();
    let mut s = lp657_session();
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "Lp664CarrierObserve",
        "Disposable carrier falsifier.",
        lp664_carrier_observe,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert!(
        s.eval_request("InputString[];Lp664CarrierObserve[]")
            .is_err()
    );
    let old = Arc::clone(&s.request_interrupt_control.borrow());
    s.next_request_generation.set(0);
    let accepted = s.accept_cancellable_request().unwrap();
    let current = Arc::clone(&s.request_interrupt_control.borrow());
    assert!(!Arc::ptr_eq(&old, &current));
    drop(accepted);
    let lease = enabled.lease();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            lease.allow_current_thread();
            assert!(Arc::ptr_eq(&current, &s.request_interrupt_control.borrow()));
            assert_eq!(s.resume_suspended_evaluation("reply").unwrap(), Expr::small_integer(1));
            lp657_quiescent();
            let mut next = lp657_session();
            assert_eq!(next.eval_text("LpProbeRoot[]").unwrap().value, Expr::small_integer(1));
            lp657_quiescent();
            eprintln!("LP664 CARRIER LIFETIME: PASS subsequent session receives its own control; open=0 faults=0");
        }).join().unwrap();
    });
}

thread_local! {
    static LP664_PANIC_RESUME: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) };
}

fn lp664_catch_resume(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let mut nested = LP664_PANIC_RESUME.with_borrow_mut(|slot| slot.take().unwrap());
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        nested.resume_suspended_evaluation("reply")
    }));
    assert!(panic.is_err());
    drop(nested);
    lp657_reset_root(s, "carrier-unwind-restores-outer");
    eprintln!(
        "LP664 CARRIER UNWIND: PASS panic crosses private resume; next free start belongs to outer session"
    );
    Ok(Expr::small_integer(1))
}

#[test]
fn lp664_carrier_unwind_restores_outer() {
    let _enabled = test_support::enabled();
    let mut nested = lp657_session();
    assert!(nested.eval_request("InputString[];LpProbePanic[]").is_err());
    LP664_PANIC_RESUME.with_borrow_mut(|slot| *slot = Some(nested));
    let mut outer = lp657_session();
    outer.register_vm_test_callback(BuiltinSpec::ordinary(
        "Lp664CatchResume",
        "Disposable resume unwind falsifier.",
        lp664_catch_resume,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert_eq!(
        outer.eval_text("Lp664CatchResume[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

fn lp664_rollover_loop(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let n: usize = std::env::var("LP664_ROLLOVERS")
        .unwrap_or_else(|_| "1".into())
        .parse()
        .unwrap();
    for _ in 0..n {
        s.next_request_generation.set(0);
        let before = Arc::clone(&s.request_interrupt_control.borrow());
        let request = s.accept_cancellable_request().unwrap();
        assert!(!Arc::ptr_eq(&before, &s.request_interrupt_control.borrow()));
        drop(request);
    }
    eprintln!("LP664 ROLLOVER COST: PASS replacements={n}");
    Ok(Expr::small_integer(1))
}

#[test]
fn lp664_rare_rollover_cost() {
    let enabled = std::env::var_os("LP664_ROLLOVER_ENABLED").is_some();
    let _enabled = enabled.then(test_support::enabled);
    let mut session = lp657_session();
    session.register_vm_test_callback(BuiltinSpec::ordinary(
        "Lp664RolloverLoop",
        "Disposable cold-path cost probe.",
        lp664_rollover_loop,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert_eq!(
        session.eval_text("Lp664RolloverLoop[]").unwrap().value,
        Expr::small_integer(1)
    );
    if enabled {
        lp657_quiescent();
    }
}

fn lp664_reset_between_pause_and_resume(deferred: bool) {
    let _enabled = test_support::enabled();
    let mut s = lp660_session();
    if deferred {
        {
            let _publication = crate::runtime::profiling::lease::publish()
                .expect("STOP: lease holder must publish profiling flags");
            crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
        };
    }
    assert!(s.eval_request("InputString[];Lp660Observe[]").is_err());
    let mut other = lp657_session();
    other.eval_rum_profile_reset(&[]).unwrap();
    assert_eq!(
        s.resume_suspended_evaluation("reply").unwrap(),
        Expr::small_integer(1)
    );
    lp660_resume_terminal(if deferred {
        "carrier-inactive-pause-external-enable"
    } else {
        "carrier-external-reset-invalidates-context"
    });
    eprintln!(
        "LP664 EXTERNAL RESET: PASS deferred={deferred} resumed compound phase owner=current session"
    );
}

#[test]
fn lp664_carrier_external_reset_invalidates_context() {
    lp664_reset_between_pause_and_resume(false);
}

#[test]
fn lp664_carrier_inactive_pause_external_enable() {
    lp664_reset_between_pause_and_resume(true);
}

#[test]
fn lp664_carrier_cap_pause_external_reset() {
    let _enabled = test_support::enabled();
    // Force the actual production cap-retirement branch on an existing epoch.
    // A zero test_limit alone leaves no epoch and permits lazy default creation.
    let retired = test_support::epoch();
    assert!(retired.storage(32 * 1024 * 1024).is_none());
    assert!(!retired.is_valid());
    let mut s = lp660_session();
    assert!(s.eval_request("InputString[];Lp660Observe[]").is_err());
    assert!(!retired.is_valid());
    let mut other = lp657_session();
    other.eval_rum_profile_reset(&[]).unwrap();
    assert_eq!(
        s.resume_suspended_evaluation("reply").unwrap(),
        Expr::small_integer(1)
    );
    lp660_resume_terminal("carrier-cap-pause-external-reset");
    eprintln!(
        "LP664 CAP RESET: PASS resumed phase owner=current session after confirmed diagnostic-cap retirement"
    );
}

// Brief 665: preserve the missing selection event as an exact owner assertion.
thread_local! {
    static LP665_CAP_NESTED: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) };
}

fn lp665_nested_cap_resume(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let mut nested = LP665_CAP_NESTED.with_borrow_mut(|cell| cell.take().unwrap());
    let foreign = Arc::clone(&s.request_interrupt_control.borrow());
    assert!(!Arc::ptr_eq(
        &foreign,
        &nested.request_interrupt_control.borrow()
    ));
    assert_eq!(
        nested.resume_suspended_evaluation("reply").unwrap(),
        Expr::small_integer(1)
    );
    drop(nested);
    lp657_reset_root(s, "665-cap-nested-private-restores-outer");
    eprintln!(
        "LP665 NESTED CAP: PASS direct private resume owner=inner restored=outer after cap, rollover, external reset"
    );
    Ok(Expr::small_integer(1))
}

#[test]
fn lp665_carrier_cap_nested_rollover_external_reset() {
    let _enabled = test_support::enabled();
    let retired = test_support::epoch();
    assert!(retired.storage(32 * 1024 * 1024).is_none());
    assert!(!retired.is_valid());
    let mut nested = lp660_session();
    assert!(nested.eval_request("InputString[];Lp660Observe[]").is_err());
    let previous = Arc::clone(&nested.request_interrupt_control.borrow());
    nested.next_request_generation.set(0);
    drop(nested.accept_cancellable_request().unwrap());
    assert!(!Arc::ptr_eq(
        &previous,
        &nested.request_interrupt_control.borrow()
    ));
    LP665_CAP_NESTED.with_borrow_mut(|cell| *cell = Some(nested));
    let mut outer = lp660_session();
    outer.eval_rum_profile_reset(&[]).unwrap();
    outer.register_vm_test_callback(BuiltinSpec::ordinary(
        "Lp665NestedCapResume",
        "Disposable exact resumed owner falsifier.",
        lp665_nested_cap_resume,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert_eq!(
        outer.eval_text("Lp665NestedCapResume[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp665_carrier_cap_handoff_external_reset() {
    let enabled = test_support::enabled();
    let retired = test_support::epoch();
    assert!(retired.storage(32 * 1024 * 1024).is_none());
    assert!(!retired.is_valid());
    let mut s = lp660_session();
    assert!(s.eval_request("InputString[];Lp660Observe[]").is_err());
    let old = Arc::clone(&s.request_interrupt_control.borrow());
    s.next_request_generation.set(0);
    drop(s.accept_cancellable_request().unwrap());
    assert!(!Arc::ptr_eq(&old, &s.request_interrupt_control.borrow()));
    let mut other = lp657_session();
    other.eval_rum_profile_reset(&[]).unwrap();
    assert_eq!(other.eval_text("7").unwrap().value, Expr::small_integer(7));
    let lease = enabled.lease();
    std::thread::scope(|threads| {
        threads.spawn(move || {
            lease.allow_current_thread();
            assert_eq!(s.resume_suspended_evaluation("reply").unwrap(), Expr::small_integer(1));
            lp660_resume_terminal("665-cap-rollover-handoff-external-reset");
            eprintln!("LP665 HANDOFF CAP: PASS owner=current session after cap, rollover, handoff and external reset; open=0 faults=0");
        }).join().unwrap();
    });
}

fn lp665_cap_unwind_observe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let mut nested = LP664_PANIC_RESUME.with_borrow_mut(|cell| cell.take().unwrap());
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        nested.resume_suspended_evaluation("reply")
    }));
    assert!(unwind.is_err());
    drop(nested);
    let actual = Call::start_from_active(
        AggregateKey::Runtime {
            phase: "function.apply.evaluate",
            source: None,
        },
        Policy::Expr,
    )
    .expect("outer execution control survives inner unwind");
    let (owner, _, _) = actual.inner.epoch.inspect(actual.inner.record).unwrap();
    assert!(Arc::ptr_eq(
        &owner.control,
        &s.request_interrupt_control.borrow()
    ));
    actual.finish(Outcome::Ok);
    lp657_reset_root(s, "665-cap-private-unwind-restores-outer");
    eprintln!(
        "LP665 UNWIND CAP: PASS panic across cap-retired private resume restores exact outer control before any new sessionful start"
    );
    Ok(Expr::small_integer(1))
}

#[test]
fn lp665_carrier_cap_unwind_restores_outer() {
    let _enabled = test_support::enabled();
    let retired = test_support::epoch();
    assert!(retired.storage(32 * 1024 * 1024).is_none());
    assert!(!retired.is_valid());
    let mut nested = lp657_session();
    assert!(nested.eval_request("InputString[];LpProbePanic[]").is_err());
    LP664_PANIC_RESUME.with_borrow_mut(|cell| *cell = Some(nested));
    let mut outer = lp657_session();
    outer.eval_rum_profile_reset(&[]).unwrap();
    outer.register_vm_test_callback(BuiltinSpec::ordinary(
        "Lp665CapUnwindObserve",
        "Disposable cap and unwind carrier falsifier.",
        lp665_cap_unwind_observe,
        MemoryGrowthContract::NonAmplifying,
    ));
    assert_eq!(
        outer.eval_text("Lp665CapUnwindObserve[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp665_carrier_cap_external_reset_second_pause() {
    let _enabled = test_support::enabled();
    let retired = test_support::epoch();
    assert!(retired.storage(32 * 1024 * 1024).is_none());
    assert!(!retired.is_valid());
    let mut s = lp660_session();
    assert!(s.eval_request("InputString[];InputString[];7").is_err());
    assert!(!retired.is_valid());
    let mut other = lp657_session();
    other.eval_rum_profile_reset(&[]).unwrap();
    assert!(s.resume_suspended_evaluation("first").is_err());
    let key = AggregateKey::Runtime {
        phase: "compound.item.evaluate",
        source: None,
    };
    let rows = test_support::epoch().rows();
    let c = rows.iter().find(|(actual, _)| *actual == key).unwrap().1;
    assert_eq!(
        (c.calls, c.ok, c.err, c.abandoned, c.open),
        (0, 0, 0, 0, 1),
        "fresh post-reset phase must remain open at the second pause"
    );
    assert_eq!(
        s.resume_suspended_evaluation("second").unwrap(),
        Expr::small_integer(7)
    );
    let rows = test_support::epoch().rows();
    let c = rows.iter().find(|(actual, _)| *actual == key).unwrap().1;
    assert_eq!((c.calls, c.ok, c.err, c.abandoned, c.open), (2, 2, 0, 0, 0));
    lp657_quiescent();
    eprintln!(
        "LP665 CAP SECOND PAUSE: PASS fresh epoch phase remains open across second pause and completes exactly; calls=2 ok=2 err=0 abandoned=0 open=0 faults=0"
    );
}
