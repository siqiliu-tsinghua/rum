use super::*;
use rum_runtime::ClosurePrintSink;
use std::time::Instant;

fn between(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    if args[1] == Expr::small_integer(1) || args[1] == args[0] {
        return s.evaluate(Expr::call(
            system_expr("InputString"),
            vec![Expr::string("end")],
        ));
    }
    Ok(system_expr("True"))
}

fn two_stops(n: usize) -> Session {
    let mut s = installed(None);
    s.register_builtin(BuiltinSpec::ordinary(
        "BetweenStops",
        "compare",
        between,
        Growth::Delegated,
    ));
    let last = n + 2;
    let call = format!("SavedExactly[{{{last}}},Range[{last}],SameTest->BetweenStops]");
    let e = s.eval_request(&call).unwrap_err();
    assert!(
        matches!(e.error, SessionRequestError::InputRequired { .. }),
        "{:?}",
        e.error
    );
    let start = Instant::now();
    let e = s.resume_eval_request_with_input("no").unwrap_err();
    eprintln!("{n} true replies between stops: {:?}", start.elapsed());
    assert!(
        matches!(e.error, SessionRequestError::InputRequired { .. }),
        "{:?}",
        e.error
    );
    s
}

#[test]
fn many_true_iterative_drop() {
    let s = two_stops(32_768);
    let start = Instant::now();
    drop(s);
    eprintln!("drop after second wait: {:?}", start.elapsed());
}

#[test]
fn many_true_parked_trace_and_cancellation() {
    let mut fixed = None;
    for n in [8, 1_024, 32_768] {
        let mut s = two_stops(n);
        let mut seen = backing::Seen::default();
        let start = Instant::now();
        s.test_trace_parked_relation(&mut seen);
        eprintln!(
            "trace {n}: roots={} storage={} {:?}",
            seen.roots,
            seen.bytes,
            start.elapsed()
        );
        assert!(seen.roots >= n + 2);
        assert_eq!(s.test_relation_working_bytes(), 0);
        // Exactly one scalar row with n+2 cells, no chain of true replies.
        let rest = seen.bytes - (size_of::<Vec<bool>>() + n + 2);
        assert_eq!(rest, *fixed.get_or_insert(rest));
        let handle = s.request_cancel_handle();
        let start = Instant::now();
        handle.cancel();
        s.finish_cancelled_pending_evaluation_request().unwrap();
        eprintln!("cancel {n}: {:?}", start.elapsed());
        assert!(s.pending_input_request().is_none());
    }
}

fn reply(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let slots = SharedArgs::new(vec![Expr::string("n".repeat(65536))]);
    let owner = slots.downgrade();
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        move |line| {
            assert_eq!(line, "next");
            assert!(
                !owner.is_alive(),
                "wake kept the by-value non-True operand alive"
            );
        },
    )));
    s.test_note_relation("reply", 0, 0);
    // Plain list data has no stability-cache alias (see the compound
    // expression disposal control). The weak observer sees this reply alone.
    Ok(Expr::call_with_shared_args(system_expr("List"), slots))
}

fn reply_disposal(route: &str, args: &str, hits: usize) {
    let mut s = installed(None);
    s.register_builtin(BuiltinSpec::ordinary(
        "LargeReply",
        "weak witness",
        reply,
        Growth::Delegated,
    ));
    let source = format!(
        r#"hits=0;{route}[{args},SameTest->Function[{{i,j}},If[j==1,InputString["first"];LargeReply[],Print["next"];hits=hits+1;False]]]"#
    );
    let e = s.eval_request(&source).unwrap_err();
    assert!(
        matches!(e.error, SessionRequestError::InputRequired { .. }),
        "{:?}",
        e.error
    );
    let done = s.resume_eval_request_with_input("go").unwrap();
    assert!(done.prints.is_empty());
    assert!(names(&s.test_take_relation_events()).contains(&"reply"));
    assert_eq!(
        s.eval_request("hits").unwrap().value.to_string(),
        hits.to_string()
    );
}

#[test]
fn matrix_non_true_wake_reply_dies_before_the_next_pair() {
    reply_disposal(SAVED, "{1},{1,2}", 1)
}

#[test]
fn duplicate_non_true_wake_reply_dies_before_the_next_pair() {
    reply_disposal("SavedUnique", "{0,1,2}", 2)
}

fn cancel_mid_row(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    if args[1] == Expr::small_integer(16_384) {
        s.evaluate(Expr::call(system_expr("Print"), vec![Expr::string("poll")]))?;
    } else if args[1] == Expr::small_integer(16_385) {
        s.test_note_relation("overshoot", 0, 0);
    }
    between(s, &system_expr("BetweenStops"), args)
}

#[test]
fn cancellation_is_polled_during_the_continued_row() {
    use std::sync::{Arc, Mutex};
    let mut s = installed(None);
    s.register_builtin(BuiltinSpec::ordinary(
        "CancelMidRow",
        "poll",
        cancel_mid_row,
        Growth::Delegated,
    ));
    let handle = s.request_cancel_handle();
    let signal = Arc::new(Mutex::new(None));
    let witness = signal.clone();
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        move |line| {
            assert_eq!(line, "poll");
            *witness.lock().unwrap() = Some(Instant::now());
            handle.cancel();
        },
    )));
    let pending = s
        .eval_request("SavedExactly[{32770},Range[32770],SameTest->CancelMidRow]")
        .unwrap_err();
    assert!(matches!(
        pending.error,
        SessionRequestError::InputRequired { .. }
    ));
    let done = s.resume_eval_request_with_input("go").unwrap();
    let latency = signal.lock().unwrap().unwrap().elapsed();
    let events = s.test_take_relation_events();
    eprintln!("poll at 16384 to retired: {latency:?} {events:?}");
    assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
    assert!(!names(&events).contains(&"overshoot"));
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.test_relation_working_bytes(), 0);
}

#[test]
fn pair_wait_refusal_retires_the_child_and_runs_cleanup_once() {
    let attempt = |limit| {
        let mut s = installed(Some(limit));
        let result=s.eval_request(r#"SavedExactly[Range[256],Range[256],SameTest->Function[WithCleanup[InputString["wait"],Print["retire"]]]]"#);
        let events = s.test_take_relation_events();
        eprintln!(
            "pair park {limit}: {events:?} {:?}",
            result
                .as_ref()
                .map(|d| (&d.termination, &d.prints))
                .map_err(|e| &e.error)
        );
        assert_eq!(s.test_relation_working_bytes(), 0);
        if limit == AMPLE {
            assert!(matches!(
                result.unwrap_err().error,
                SessionRequestError::InputRequired { .. }
            ));
            s.request_cancel_handle().cancel();
            s.finish_cancelled_pending_evaluation_request().unwrap();
        } else {
            let done = result.unwrap();
            assert_eq!(done.termination, Some(EvalTerminationReason::MemoryLimit));
            assert_eq!(done.prints, ["retire"]);
        }
        assert!(s.pending_input_request().is_none());
        assert_eq!(s.retention_snapshot().unwrap().live, 0);
        assert_eq!(s.eval_request("42").unwrap().value, Expr::small_integer(42));
        *events.last().unwrap()
    };
    let (site, bytes, _, s, r) = attempt(AMPLE);
    assert_eq!(site, "grant");
    assert!(bytes >= 256 * (size_of::<Vec<bool>>() + 256 + 2 * size_of::<Expr>()));
    let limit = s + r + bytes - 1;
    assert_eq!(attempt(limit), ("refusal", bytes, limit, s, r));
}
