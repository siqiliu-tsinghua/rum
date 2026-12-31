//! Saved FoldList retained-cursor owner: admission boundaries, wait
//! transfers, teardown and controls for the saved native route.
use super::{BuiltinSpec, Growth, Session, installed, unique};
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{EvalError, system_expr};
use rum_runtime::{RuntimeInputRequest, SessionRequestError};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

mod waits;

thread_local! {
    static TICKS: RefCell<usize> = const { RefCell::new(0) };
    static PROBES: RefCell<Vec<(usize, usize, usize, usize)>> = const { RefCell::new(Vec::new()) };
}

fn tick(_: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    TICKS.with_borrow_mut(|ticks| *ticks += 1);
    Ok(Expr::small_integer(0))
}

/// Record (drive entries, wake entries, lease-charged, walk-admitted) and
/// check the lease discipline at every observation. While a parked frame
/// owns the state, no entry exists: the owner is the frame's S side.
fn probe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let (drive, wake) = s.retained_cursor_live_entries();
    let charged = s.retained_cursor_charged_bytes();
    let walk = s.retained_cursor_walk_admission_bytes();
    assert!(s.retained_cursor_discipline().is_ok());
    assert!(drive + wake <= 1, "at most one live entry per drive");
    PROBES.with_borrow_mut(|probes| probes.push((drive, wake, charged, walk)));
    let read = unique(s.registered_builtin_specs())["MemoryInUse"]
        .handler
        .unwrap();
    read(s, &system_expr("MemoryInUse"), &SharedArgs::new(vec![]))
}

/// A one-character string with a 4096-slot backing: its clone collapses the
/// capacity, its move into the history keeps it.
fn big_cap(_: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let mut text = String::with_capacity(4096);
    text.push('x');
    Ok(Expr::string(text))
}

fn panic_step(_: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    panic!("owner step panicked");
}

fn owner_session() -> Session {
    let mut s = installed();
    let fold = unique(s.registered_builtin_specs())["FoldList"];
    s.register_builtin(BuiltinSpec::ordinary(
        "SavedFold",
        "saved FoldList owner",
        fold.handler.unwrap(),
        fold.memory_growth,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "Tick",
        "callback tick",
        tick,
        Growth::NonAmplifying,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "OwnerProbe",
        "entry observation",
        probe,
        Growth::Delegated,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "BigCap",
        "collapsed-capacity string",
        big_cap,
        Growth::Delegated,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "PanicStep",
        "callback panic",
        panic_step,
        Growth::NonAmplifying,
    ));
    s
}

fn reset() {
    TICKS.with_borrow_mut(|ticks| *ticks = 0);
    PROBES.with_borrow_mut(|probes| probes.clear());
}

fn saved_items(body: &str, items: &str) -> String {
    format!("SavedFold[Function[{{a,i}}, {body}], 0, {{{items}}}]")
}

fn saved(body: &str) -> String {
    saved_items(body, "1")
}

fn constrained_items(body: &str, items: &str, budget: usize) -> String {
    format!(
        "MemoryConstrained[{}, MemoryInUse[]+{budget}, blocked]",
        saved_items(body, items)
    )
}

fn equals(session: &mut Session, value: &Expr, expected: &str) -> bool {
    session
        .lower_text(expected)
        .is_ok_and(|text| *value == text)
}

/// The outcome of one constrained run: parked at a wait, blocked by the
/// memory fallback, or completed with a rendered value.
#[derive(PartialEq, Eq, Debug)]
enum Outcome {
    Parked,
    Blocked,
    Completed(String),
}

fn run(body: &str, budget: usize) -> (Session, Outcome) {
    run_items(body, "1", budget)
}

fn run_items(body: &str, items: &str, budget: usize) -> (Session, Outcome) {
    let mut session = owner_session();
    reset();
    match session.eval_request(&constrained_items(body, items, budget)) {
        Ok(out) => {
            let value = out.value.clone();
            let blocked = equals(&mut session, &value, "blocked");
            (
                session,
                if blocked {
                    Outcome::Blocked
                } else {
                    Outcome::Completed(value.to_string())
                },
            )
        }
        Err(failure) => match failure.error {
            SessionRequestError::InputRequired { .. } => (session, Outcome::Parked),
            _ => (session, Outcome::Blocked),
        },
    }
}

/// Bisect the smallest `MemoryInUse[]+k` budget for which the predicate
/// holds; the budget is monotone in k.
fn minimal_budget(body: &str, admitted: impl Fn(&Outcome) -> bool) -> usize {
    let mut high = 4096usize;
    while !admitted(&run(body, high).1) {
        high *= 2;
        assert!(high <= 1 << 22, "no admitting budget found for {body}");
    }
    let mut low = 0;
    while low + 1 < high {
        let mid = (low + high) / 2;
        if admitted(&run(body, mid).1) {
            high = mid;
        } else {
            low = mid;
        }
    }
    high
}

#[test]
fn saved_fold_entry_refusal_precedes_the_first_effect() {
    let body = "Tick[]; 0";
    let boundary = minimal_budget(
        body,
        |outcome| matches!(outcome, Outcome::Completed(value) if value == "List[0, 0]"),
    );
    // One byte short: the drive refuses before the first callback runs,
    // leaving zero effect behind.
    let (session, outcome) = run(body, boundary - 1);
    assert_eq!(outcome, Outcome::Blocked);
    assert_eq!(TICKS.with_borrow(|t| *t), 0, "no callback may run");
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
    // The exact boundary completes the fold with the entry admitted.
    let (session, outcome) = run(body, boundary);
    assert_eq!(outcome, Outcome::Completed("List[0, 0]".into()));
    assert_eq!(TICKS.with_borrow(|t| *t), 1);
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
}

#[test]
fn saved_fold_freeze_refusal_retires_the_wait_and_keeps_the_session_usable() {
    let body = "Tick[]; InputString[\"w\"]; a+i";
    let boundary = minimal_budget(body, |outcome| *outcome == Outcome::Parked);
    // One byte short at the freeze: the callback ran (the tick), the wait
    // was never installed, and the child suspension the wait raised is
    // retired by the refusal itself.
    let (mut session, outcome) = run(body, boundary - 1);
    assert_eq!(outcome, Outcome::Blocked);
    assert_eq!(
        TICKS.with_borrow(|t| *t),
        1,
        "the callback reached the wait"
    );
    assert!(matches!(
        session
            .resume_eval_request_with_input("late")
            .unwrap_err()
            .error,
        SessionRequestError::Other { .. }
    ));
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
    assert_eq!(
        session.eval_request("1+1").unwrap().value.to_string(),
        "2",
        "the session stays usable after the refusal"
    );
    // The exact boundary parks the wait; the wake's completion needs room
    // for the answer's adoption and the published result, so the completion
    // witness uses the unconstrained drive at the end of this test.
    let (session, outcome) = run(body, boundary);
    assert_eq!(outcome, Outcome::Parked);
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
    let mut session = owner_session();
    reset();
    session
        .eval_request(&saved("Tick[]; InputString[\"w\"]; a+i"))
        .expect_err("an unconstrained wait parks");
    let resumed = session.resume_eval_request_with_input("go").unwrap();
    assert!(equals(&mut session, &resumed.value, "{0,1}"));
}

/// Both callbacks wait once: freeze → wake → re-establish → adopt →
/// successor transfer → second wake → re-establish → adopt → take.
#[test]
fn saved_fold_two_wait_drive_transfers_ownership_exactly_once() {
    let body = "Tick[]; OwnerProbe[]; InputString[\"w\"]; a+i";
    let mut session = owner_session();
    reset();
    let failure = session
        .eval_request(&saved_items(body, "1,2"))
        .expect_err("the first callback parks");
    assert!(matches!(
        failure.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest { .. }
        }
    ));
    assert_eq!(TICKS.with_borrow(|t| *t), 1);
    let failure = session
        .resume_eval_request_with_input("go1")
        .expect_err("the successor callback parks");
    assert!(matches!(
        failure.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest { .. }
        }
    ));
    assert_eq!(TICKS.with_borrow(|t| *t), 2);
    let resumed = session.resume_eval_request_with_input("go2").unwrap();
    assert!(equals(&mut session, &resumed.value, "{0,1,3}"));
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
    // The first probe sees the drive entry; the successor callback's probe
    // sees no entry at all: the successor transfer consumed the entry and
    // the installed frame owns the state on the S side for the whole of
    // the resumed callback's evaluation. One owner at every point.
    let probes = PROBES.with_borrow(|probes| probes.clone());
    assert_eq!(probes.len(), 2);
    assert_eq!(probes[0].0, 1, "the drive entry");
    assert!(probes[0].2 + probes[0].3 > 0);
    assert_eq!(
        probes[1],
        (0, 0, 0, 0),
        "the successor frame owns the state during the resumed callback"
    );
}

#[test]
fn saved_fold_successor_shell_refusal_completes_with_the_memory_error() {
    let body = "Tick[]; InputString[\"w\"]; a+i";
    // The successor boundary: the first resume must park again at the
    // second callback's wait.
    let second_wait_parks = |budget: usize| {
        let (mut session, outcome) = run_items(body, "1,2", budget);
        if outcome != Outcome::Parked {
            return false;
        }
        matches!(
            session.resume_eval_request_with_input("go1"),
            Err(failure) if matches!(
                failure.error,
                SessionRequestError::InputRequired { .. }
            )
        )
    };
    let mut boundary = 4096usize;
    while !second_wait_parks(boundary) {
        boundary *= 2;
        assert!(boundary <= 1 << 22, "no successor boundary found");
    }
    let mut low = 0;
    while low + 1 < boundary {
        let mid = (low + boundary) / 2;
        if second_wait_parks(mid) {
            boundary = mid;
        } else {
            low = mid;
        }
    }
    // One byte short at the successor shell: the second callback never
    // runs, the transfer refused, and the constrained fold falls back.
    let mut session = owner_session();
    reset();
    let failure = session
        .eval_request(&constrained_items(body, "1,2", boundary - 1))
        .expect_err("the first wait parks");
    assert!(matches!(
        failure.error,
        SessionRequestError::InputRequired { .. }
    ));
    let resumed = session
        .resume_eval_request_with_input("go1")
        .expect("the refused transfer returns the fallback");
    assert!(equals(&mut session, &resumed.value, "blocked"));
    assert_eq!(
        TICKS.with_borrow(|t| *t),
        1,
        "the second callback never ran"
    );
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
    // The exact boundary parks at the successor wait again; the full drive
    // completes unconstrained.
    let mut session = owner_session();
    reset();
    session
        .eval_request(&constrained_items(body, "1,2", boundary))
        .expect_err("the first wait parks");
    session
        .resume_eval_request_with_input("go1")
        .expect_err("the successor wait parks");
    assert_eq!(TICKS.with_borrow(|t| *t), 2);
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    let mut session = owner_session();
    reset();
    session
        .eval_request(&saved_items(body, "1,2"))
        .expect_err("the first wait parks");
    session
        .resume_eval_request_with_input("go1")
        .expect_err("the successor wait parks");
    let resumed = session.resume_eval_request_with_input("go2").unwrap();
    assert!(equals(&mut session, &resumed.value, "{0,1,3}"));
}

#[test]
fn saved_fold_adoption_charges_the_collapsed_clone_capacity() {
    let mut session = owner_session();
    reset();
    let out = session
        .eval_request(&saved_items("OwnerProbe[]; If[i==1, BigCap[], 0]", "1,2"))
        .unwrap();
    assert_eq!(
        out.value.to_string(),
        "List[0, \"x\", 0]",
        "the moved string keeps its value"
    );
    let probes = PROBES.with_borrow(|probes| probes.clone());
    assert_eq!(probes.len(), 2);
    let growth = probes[1].3 - probes[0].3;
    // The history keeps the moved 4096-capacity string, but the current
    // clone collapses its capacity to one slot: a proxy-priced clone would
    // charge the backing twice.
    assert!(
        growth < 5000,
        "the collapsed clone must not charge the moved backing twice ({growth})"
    );
    assert!(growth > 4000, "the moved backing is still charged once");
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
}

#[test]
fn saved_fold_panics_leave_no_entry_behind() {
    for (body, wait_first) in [
        ("PanicStep[]", false),
        ("InputString[\"w\"]; PanicStep[]", true),
    ] {
        let mut session = owner_session();
        reset();
        if wait_first {
            session
                .eval_request(&saved(body))
                .expect_err("the wait parks before the panic site");
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if wait_first {
                session
                    .resume_eval_request_with_input("boom")
                    .map(|_| ())
                    .map_err(|_| ())
            } else {
                session
                    .eval_request(&saved(body))
                    .map(|_| ())
                    .map_err(|_| ())
            }
        }));
        assert!(outcome.is_err(), "the panic must reach the caller");
        assert_eq!(
            session.retained_cursor_live_entries(),
            (0, 0),
            "wait_first={wait_first}"
        );
        assert!(session.retained_cursor_discipline().is_ok());
    }
}

#[test]
fn saved_fold_cancellation_at_each_wait_leaves_no_entry() {
    for body in [
        "InputString[\"w\"]",
        "InputString[\"w1\"]; InputString[\"w2\"]",
    ] {
        let mut session = owner_session();
        reset();
        let handle = session.request_cancel_handle();
        session
            .eval_request(&saved(body))
            .expect_err("the first wait parks");
        if body.contains("w2") {
            session
                .resume_eval_request_with_input("go1")
                .expect_err("the same callback's second wait parks");
        }
        handle.cancel();
        session
            .finish_cancelled_pending_evaluation_request()
            .expect("cancelling a parked wait retires it");
        assert_eq!(session.retained_cursor_live_entries(), (0, 0), "{body}");
        assert!(session.retained_cursor_discipline().is_ok());
        assert_eq!(
            session.eval_request("2+2").unwrap().value.to_string(),
            "4",
            "{body}: the session stays usable"
        );
    }
}

#[test]
fn saved_fold_controls_unarmed_nested_and_snapshot_clean() {
    // Unarmed: the drive completes, no lease is ever created and the S-side
    // snapshot stays absent even while the entry is live.
    let mut session = owner_session();
    reset();
    let out = session.eval_request(&saved("OwnerProbe[]; a+i")).unwrap();
    assert!(equals(&mut session, &out.value, "{0,1}"));
    assert!(session.retention_snapshot().is_none());
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    let probes = PROBES.with_borrow(|probes| probes.clone());
    assert_eq!(probes.len(), 1);
    assert_eq!(probes[0].2, 0, "unarmed entries are never leased");
    assert!(probes[0].3 > 0, "unarmed entries are walk-admitted");

    // Nested saved drives hold distinct slots and both complete.
    let mut session = owner_session();
    reset();
    let out = session
        .eval_request(&saved("Last[SavedFold[Function[{b,j}, b+j], 0, {7}]]"))
        .unwrap();
    assert!(equals(&mut session, &out.value, "{0,7}"));
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert!(session.retained_cursor_discipline().is_ok());
}
