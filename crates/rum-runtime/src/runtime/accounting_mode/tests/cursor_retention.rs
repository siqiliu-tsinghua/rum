//! Retained-cursor store falsifiers: entry lifecycle, turn identity, regime
//! flips, lease discipline and the wake guard's origin selectivity.

use super::*;
use crate::runtime::accounting_mode::cursor::CursorOrigin;
use crate::runtime::vm::feedback::Fold;
use std::sync::Arc;

mod boundaries;
mod refusal;
mod storage;

fn admission(s: &Session) -> usize {
    s.checkpoint_memory_proxy_bytes().unwrap() + s.retained_admission_bytes().unwrap()
}

fn probe_shell() -> usize {
    // Two Arc headers, the adapter's inner pointer and the frame.
    5 * size_of::<usize>() + size_of::<ProbeFrame>()
}

/// A minimal traced state: an expression plus vector backing, so the walk
/// responds to real capacity changes.
#[derive(rum_derive::FrameRootTrace)]
struct ProbeState {
    value: Expr,
    history: Vec<Expr>,
}

fn probe_state(size: usize) -> ProbeState {
    ProbeState {
        value: Expr::string("x".repeat(size)),
        history: Vec::new(),
    }
}

fn unarmed() -> Session {
    Session::new()
}

#[test]
fn retained_cursor_scope_consumes_the_entry_on_every_exit() {
    for exit in 0..4 {
        for armed_session in [false, true] {
            let mut session = unarmed();
            if armed_session {
                session.current_memory_limit = Some(1_000_000_000);
                session.note_accounting_arm();
            }
            let state = Arc::new(probe_state(20));
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                session.with_retained_cursor(state, |_, _, _| match exit {
                    0 => Ok::<usize, EvalError>(7),
                    1 => Err(EvalError::Abort),
                    2 => panic!("probe panic"),
                    _ => Ok(0),
                })
            }));
            match exit {
                2 => assert!(outcome.is_err()),
                _ => assert!(outcome.is_ok()),
            }
            assert_eq!(
                session.retained_cursor_live_entries(),
                (0, 0),
                "exit {exit} armed {armed_session}"
            );
            assert_eq!(session.retained_cursor_charged_bytes(), 0);
            assert_eq!(session.retained_cursor_walk_admission_bytes(), 0);
            assert!(session.retained_cursor_discipline().is_ok());
        }
    }
}

#[test]
fn retained_cursor_armed_entry_is_leased_and_unarmed_entry_is_walk_admitted() {
    let mut session = armed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, turn, _| {
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            assert!(s.retained_cursor_discipline().is_ok());
            let leased = s.retained_cursor_charged_bytes();
            assert_eq!(s.retained_cursor_walk_admission_bytes(), 0);
            let snapshot = s.retention_snapshot().unwrap();
            assert_eq!(snapshot.bytes, Some(leased));
            assert_eq!(snapshot.live, 1);
            // The walk and the lease agree on the state's bytes.
            assert_eq!(s.retained_admission_bytes().unwrap(), leased);
            let _ = turn;
            Ok::<(), EvalError>(())
        })
        .unwrap();

    let mut session = unarmed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, _, _| {
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            assert_eq!(s.retained_cursor_charged_bytes(), 0);
            let walked = s.retained_cursor_walk_admission_bytes();
            assert!(walked > 0);
            assert!(s.retention_snapshot().is_none());
            assert_eq!(s.retained_admission_bytes().unwrap(), walked);
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_regime_flips_stay_byte_neutral() {
    // Pushed unarmed, armed later: the walk term becomes a lease of the
    // same size, so the admission total never moves.
    let mut session = unarmed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, _, _| {
            let walked = s.retained_cursor_walk_admission_bytes();
            assert!(walked > 0 && s.retained_cursor_charged_bytes() == 0);
            s.current_memory_limit = Some(1_000_000_000);
            s.note_accounting_arm();
            assert_eq!(s.retained_cursor_charged_bytes(), walked);
            assert_eq!(s.retained_cursor_walk_admission_bytes(), 0);
            assert_eq!(s.retained_admission_bytes().unwrap(), walked);
            assert!(s.retained_cursor_discipline().is_ok());
            // A disarm keeps the lease live: the entry stays
            // single-counted while armed again, and the charge pass on the
            // next arm is a no-op for it.
            s.current_memory_limit = None;
            s.note_accounting_arm();
            assert_eq!(s.retained_cursor_charged_bytes(), walked);
            s.current_memory_limit = Some(1_000_000_000);
            s.note_accounting_arm();
            assert_eq!(s.retained_cursor_charged_bytes(), walked);
            assert_eq!(s.retained_admission_bytes().unwrap(), walked);
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_stale_and_replayed_turns_are_refused() {
    let mut session = armed();
    let mut fold = blank_fold();
    let stale = session
        .with_retained_cursor(Arc::new(probe_state(20)), |_, turn, _| {
            Ok::<RetainedCursorTurn, EvalError>(turn.replay_for_test())
        })
        .unwrap();
    // The scope consumed the entry: every op refuses the dead turn before
    // any effect. The fold is unchanged by the refusal.
    assert!(matches!(
        session.adopt_fold_list_step(&stale, &mut fold, Expr::small_integer(1)),
        Err(EvalError::VmError { .. })
    ));
    assert!(fold.history.is_empty() && fold.current.is_none());
    assert!(session.take_fold_list_result(&stale, &mut fold).is_err());
    // A fresh scope may reuse the freed slot with a new epoch; inside it
    // the live turn adopts, and the replayed turn from the earlier epoch
    // still refuses even while that scope is live.
    let mut fold = blank_fold();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, turn, _| {
            assert!(
                s.adopt_fold_list_step(turn, &mut fold, Expr::small_integer(1))
                    .is_ok()
            );
            assert_eq!(fold.history, vec![Expr::small_integer(1)]);
            assert!(matches!(
                s.adopt_fold_list_step(&stale, &mut fold, Expr::small_integer(2)),
                Err(EvalError::VmError { .. })
            ));
            assert_eq!(fold.history, vec![Expr::small_integer(1)]);
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_discipline_catches_an_injected_violation() {
    let mut session = armed();
    let state = Arc::new(probe_state(20));
    session
        .with_retained_cursor(state, |s, _, _| {
            // Forge the forbidden state: charged without a lease.
            let bytes = {
                let route = s.accounting_route.as_mut().unwrap();
                let entry = route.cursors[0].entry.as_mut().unwrap();
                entry.lease = None;
                entry.bytes
            };
            assert_eq!(
                s.retained_cursor_discipline(),
                Err("charged entry holds no lease")
            );
            // Restore a lease of exactly the entry's bytes; the scoped
            // check must then hold beside a foreign lease whose bytes are
            // not the entry's contribution.
            let mut lease = RetentionLease::new(s);
            lease.resize(Some(bytes));
            let route = s.accounting_route.as_mut().unwrap();
            let entry = route.cursors[0].entry.as_mut().unwrap();
            entry.lease = Some(lease);
            assert!(s.retained_cursor_discipline().is_ok());
            let mut foreign = RetentionLease::new(s);
            foreign.resize(Some(1_024));
            assert!(s.retained_cursor_discipline().is_ok());
            let snapshot = s.retention_snapshot().unwrap();
            assert_eq!(snapshot.bytes, Some(bytes + 1_024));
            assert_eq!(s.retained_cursor_charged_bytes(), bytes);
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_wake_guard_consumes_only_wake_origins() {
    let mut session = crate::runtime::test_builtins::session_with_test_control_builtins();
    session.eval_request("InputString[\"park\"]").unwrap_err();
    let generation = session.pending_suspension_generation().unwrap();
    let drive_state = Arc::new(probe_state(20));
    let wake_state = Arc::new(probe_state(20));
    session
        .with_retained_cursor(drive_state, |s, _, _| {
            s.begin_retained_cursor(wake_state.as_ref(), CursorOrigin::Wake(generation))
                .unwrap();
            assert_eq!(s.retained_cursor_live_entries(), (1, 1));
            // The guard consumes exactly the wake-origin entry of this
            // wake; the drive entry belongs to its own scope.
            s.consume_wake_origin_cursor_entries(generation);
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_take_result_removes_the_history_contribution() {
    let mut session = armed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, turn, _| {
            let mut fold = blank_fold();
            // Grow the entry through the production adopt path first, so the
            // take's removal is a delta the entry actually holds.
            s.adopt_fold_list_step(turn, &mut fold, Expr::string("x".repeat(4_096)))
                .unwrap();
            s.adopt_fold_list_step(turn, &mut fold, Expr::string("y".repeat(4_096)))
                .unwrap();
            assert_eq!(fold.history.len(), 2);
            let before = s.retained_cursor_charged_bytes();
            let result = s.take_fold_list_result(turn, &mut fold).unwrap();
            let after = s.retained_cursor_charged_bytes();
            assert!(
                before - after > 8_000,
                "the two moved strings must leave the entry ({before} -> {after})"
            );
            assert!(fold.history.is_empty());
            let Expr::Call { args, .. } = &result else {
                panic!("the take publishes a list, got {result}");
            };
            assert_eq!(args.as_ref().len(), 2);
            assert!(s.retained_cursor_discipline().is_ok());
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[test]
fn retained_cursor_freeze_refuses_on_injected_drift() {
    let mut session = armed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, turn, _| {
            // Inject one byte of drift into the live entry's recorded bytes:
            // the freeze must refuse before any effect or install.
            {
                let route = s.accounting_route.as_mut().unwrap();
                route.cursors[0].entry.as_mut().unwrap().bytes += 1;
            }
            let frozen = s
                .freeze_retained_cursor::<ProbeState, ProbeFrame>(turn, &Arc::new(probe_state(20)));
            assert!(
                matches!(frozen, Err(EvalError::VmError { .. })),
                "drift must refuse the freeze"
            );
            // The refusal leaves the entry live; the scope guard consumes
            // it at exit. With no open child the retirement is a no-op. The
            // injected bytes also violate the lease discipline, which the
            // scoped checker reports until the entry leaves the store.
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            assert_eq!(
                s.retained_cursor_discipline(),
                Err("charged entry lease does not match its bytes")
            );
            Ok::<(), EvalError>(())
        })
        .unwrap();
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
}

#[test]
fn retained_cursor_adopt_refusal_leaves_zero_effect() {
    let mut session = armed();
    session
        .with_retained_cursor(Arc::new(probe_state(20)), |s, turn, _| {
            let entry = s.retained_cursor_charged_bytes();
            // Leave exactly one byte of headroom under the current limit:
            // the 4096-byte answer's peak projection must refuse.
            s.current_memory_limit = Some(entry + 1);
            let mut fold = blank_fold();
            let refused = s.adopt_fold_list_step(turn, &mut fold, Expr::string("x".repeat(4_096)));
            assert!(
                matches!(refused, Err(EvalError::MemoryConstraintExceeded { .. })),
                "the peak projection must refuse: {refused:?}"
            );
            assert!(
                fold.history.is_empty() && fold.current.is_none(),
                "a refused adopt must leave the fold untouched"
            );
            assert_eq!(
                s.retained_cursor_charged_bytes(),
                entry,
                "the entry keeps its exact bytes"
            );
            s.current_memory_limit = Some(1_000_000_000);
            Ok::<(), EvalError>(())
        })
        .unwrap();
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ProbeFrame;

impl crate::runtime::suspension::TypedFrame for ProbeFrame {
    type Input = Expr;
    type Output = Expr;

    fn resume<'r>(
        self: std::sync::Arc<Self>,
        _: &mut Session,
        result: Result<Expr, EvalError>,
        _: crate::runtime::suspension::ContinueToken<'r, Self>,
    ) -> crate::runtime::suspension::TypedAction<Expr> {
        crate::runtime::suspension::TypedAction::complete(result)
    }
}

fn blank_fold() -> Fold {
    Fold {
        function: Expr::small_integer(0),
        secondary: None,
        items: Vec::new().into(),
        index: 0,
        end: 1,
        implicit_limit: false,
        current: None,
        history: Vec::new(),
        width: 1,
        stride: 1,
        tail: 0,
        phase: crate::runtime::vm::feedback::Phase::Step,
        output: None,
    }
}
