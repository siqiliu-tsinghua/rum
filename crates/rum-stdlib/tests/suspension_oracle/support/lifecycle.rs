use super::{
    observe::{self, Observation},
    session,
};
use rum_runtime::{
    ClosurePrintSink, EvalTerminationReason, RuntimeInputRequest, Session, SessionRequestError,
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
};

/// Record successful stops only while a caller is checking the lifecycle.
/// This support module also runs in integration tests outside the oracle.
#[derive(Debug, PartialEq)]
pub(crate) struct Event {
    pub(crate) buffered: bool,
    pub(crate) stop: usize,
    pub(crate) reset: bool,
    pub(crate) plan: (RuntimeInputRequest, String),
}

thread_local! {
    static EVENTS: RefCell<Option<Vec<Event>>> = const { RefCell::new(None) };
}

pub(crate) fn capture(run: impl FnOnce() -> usize) -> (usize, Vec<Event>) {
    assert!(EVENTS.replace(Some(Vec::new())).is_none());
    (run(), EVENTS.take().unwrap())
}

pub(crate) fn record(
    buffered: bool,
    stop: usize,
    reset: bool,
    error: &SessionRequestError,
    answer: &str,
) {
    EVENTS.with_borrow_mut(|slot| {
        if let Some(events) = slot {
            let SessionRequestError::InputRequired { request } = error else {
                panic!("lifecycle stop {stop}: {error:?}")
            };
            events.push(Event {
                buffered,
                stop,
                reset,
                plan: (request.clone(), answer.to_owned()),
            });
        }
    });
}

// Checks a continuation owner at either of its two planned pauses. The caller
// supplies the same session configuration as its completion descriptor.
pub fn exercise(
    make: impl Fn() -> Session,
    source: &str,
    plans: &[(RuntimeInputRequest, String)],
) -> usize {
    exercise_observed(make, source, plans, |_, _, _| {})
}

pub fn exercise_observed(
    make: impl Fn() -> Session,
    source: &str,
    plans: &[(RuntimeInputRequest, String)],
    verify: impl Fn(&mut Session, usize, bool),
) -> usize {
    exercise_observed_at(make, source, plans, [0, 1], verify)
}

/// Select the first and second pause owned by a phase reached after an earlier
/// request (for example Input's parsed-answer evaluation).
pub fn exercise_observed_at(
    make: impl Fn() -> Session,
    source: &str,
    plans: &[(RuntimeInputRequest, String)],
    stops: [usize; 2],
    verify: impl Fn(&mut Session, usize, bool),
) -> usize {
    assert!(
        plans.len() >= 2,
        "lifecycle requires first and second pauses"
    );
    let source =
        format!("WithCleanup[({source});Print[\"oracle suffix\"],Print[\"oracle cleanup\"]]");
    assert!(stops[0] < stops[1] && stops[1] < plans.len());
    for (owner_pause, stop) in stops.into_iter().enumerate() {
        for reset in [false, true] {
            let mut s = make();
            let fault_check = super::faults::Check::new(&s);
            let delivered = Arc::new(Mutex::new(Vec::<String>::new()));
            let sink = delivered.clone();
            s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
                move |text: &str| sink.lock().unwrap().push(text.to_owned()),
            )));
            let handle = s.request_cancel_handle();
            let mut out = s.eval_request(&source);
            let mut previous = None;
            for (i, (planned, answer)) in plans.iter().enumerate().take(stop + 1) {
                let observed = Observation::from_output(&out);
                if let Some(previous) = &previous {
                    observe::prefix(previous, &observed).unwrap();
                }
                previous = Some(observed);
                let Err(f) = &out else {
                    panic!("lifecycle did not pause at {i}: {out:?}")
                };
                let SessionRequestError::InputRequired { request } = &f.error else {
                    panic!("lifecycle failure: {f:?}")
                };
                assert_eq!(request, planned);
                assert_eq!(s.pending_input_request(), Some(planned));
                assert!(s.eval_request("Global`oracleOverlap=1").is_err());
                assert_eq!(s.pending_input_request(), Some(planned));
                if i < stop {
                    out = s.resume_eval_request_with_input(answer);
                }
            }
            let prefix = delivered.lock().unwrap().clone();
            assert!(
                !prefix
                    .iter()
                    .any(|p| p == "oracle suffix" || p == "oracle cleanup")
            );
            if reset {
                // The Session counterpart of HostSession::reset (whose host
                // lifecycle is tested in rum-host): replace from configuration.
                s.queue_input_response("must be discarded by reset");
                fault_check.assert_unchanged();
                s = make();
                handle.cancel();
                assert_eq!(
                    *delivered.lock().unwrap(),
                    prefix,
                    "reset must run no guest cleanup"
                );
            } else {
                handle.cancel();
                let cancelled = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                observe::prefix(
                    previous.as_ref().unwrap(),
                    &Observation::from_output(&Ok(cancelled.clone())),
                )
                .unwrap();
                assert_eq!(
                    cancelled.termination,
                    Some(EvalTerminationReason::Cancelled)
                );
                assert_eq!(
                    cancelled.value.to_string(),
                    "TerminatedEvaluation[\"Cancelled\"]"
                );
                let after = delivered.lock().unwrap();
                assert!(after.starts_with(&prefix));
                assert!(!after.iter().any(|p| p == "oracle suffix"));
                assert_eq!(
                    after
                        .iter()
                        .filter(|p| p.as_str() == "oracle cleanup")
                        .count(),
                    1
                );
            }
            fault_check.assert_unchanged();
            let _fresh_fault_check = super::faults::Check::new(&s);
            assert!(s.pending_input_request().is_none());
            assert!(s.reject_overlapping_evaluation_request().is_ok());
            verify(&mut s, owner_pause, reset);
            session::fresh(&mut s).unwrap();
            session::empty_queue(&mut s).unwrap();
            record(false, stop, reset, &out.unwrap_err().error, &plans[stop].1);
        }
    }
    // Cancellation, reset, pending rejection at both pauses; completion is
    // separately driven through exactly the same descriptor by acceptance.
    6
}
