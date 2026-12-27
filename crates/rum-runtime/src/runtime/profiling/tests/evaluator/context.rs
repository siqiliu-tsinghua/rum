use super::support::{lp657_quiescent, lp657_session};
use crate::runtime::Expr;
use crate::runtime::profiling::logical::test_support;
use std::sync::{Arc, atomic::Ordering};

#[test]
fn lp657_host_root_control() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeChild[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_reset_mid_evaluation() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeRoot[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_reentrancy() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeReenter[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_two_sessions_one_thread() {
    let _enabled = test_support::enabled();
    let mut a = lp657_session();
    let mut b = lp657_session();
    assert!(!Arc::ptr_eq(
        &a.request_interrupt_control.borrow(),
        &b.request_interrupt_control.borrow()
    ));
    for index in 0..3 {
        let s = if index % 2 == 0 { &mut a } else { &mut b };
        assert_eq!(
            s.eval_text("LpProbeRoot[]").unwrap().value,
            Expr::small_integer(1)
        );
        lp657_quiescent();
    }
}

#[test]
fn lp657_thread_handoff_resume() {
    let enabled = test_support::enabled();
    let mut s = lp657_session();
    assert!(matches!(
        s.eval_request("InputString[\"handoff\"]; LpProbeRoot[]"),
        Err(_)
    ));
    let control = Arc::clone(&s.request_interrupt_control.borrow());
    let lease = enabled.lease();
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                lease.allow_current_thread();
                assert!(Arc::ptr_eq(&control, &s.request_interrupt_control.borrow()));
                assert_eq!(
                    s.resume_eval_request_with_input("reply").unwrap().value,
                    Expr::small_integer(1)
                );
                lp657_quiescent();
            })
            .join()
            .unwrap();
    });
}

#[test]
fn lp657_off_to_on() {
    let _enabled = test_support::enabled();
    {
        let _publication = crate::runtime::profiling::lease::publish()
            .expect("STOP: lease holder must publish profiling flags");
        crate::runtime::profiling::state::LEXICAL_PROFILE_ACTIVE.store(2, Ordering::Relaxed)
    };
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeRoot[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_on_to_off_to_on() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeGate[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_panic_unwind() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeUnwind[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_generation_change_inherits_open_owner() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeGeneration[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_request_control_rollover() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert_eq!(
        s.eval_text("LpProbeRollover[]").unwrap().value,
        Expr::small_integer(1)
    );
    lp657_quiescent();
}

#[test]
fn lp657_abandonment_cleanup() {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    assert!(
        s.eval_request("WithCleanup[InputString[\"blocked\"],LpProbeRoot[]]")
            .is_err()
    );
    s.abandon_pending_suspension(
        crate::runtime::suspension::AbandonReason::HelperBestEffortDiscard,
    );
    lp657_quiescent();
}
