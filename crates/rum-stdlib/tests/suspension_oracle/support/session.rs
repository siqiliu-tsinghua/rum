use super::observe::{Output, Rejection};
use rum_core::Expr;
use rum_runtime::Session;

pub fn new() -> Session {
    // The post-cutover target must run its VM children without a selector.
    // Fail loudly if an obsolete dual-engine invocation is used.
    assert!(
        matches!(
            std::env::var("RUM_ORACLE_FORCE_VM").as_deref(),
            Err(std::env::VarError::NotPresent) | Ok("0")
        ),
        "obsolete RUM_ORACLE_FORCE_VM selector: use the ordinary post-cutover target"
    );
    let session = Session::new();
    assert!(session.vm_pause_handle().is_some());
    initialize(session)
}

pub fn initialize(mut s: Session) -> Session {
    let _fault_check = super::faults::Check::new(&s);
    rum_stdlib::install_core(&mut s);
    s.eval_request("Global`log={};Global`probe::tag=\"oracle message\"")
        .unwrap();
    s
}

pub fn retire(s: &mut Session) {
    let _fault_check = super::faults::Check::new(s);
    if s.pending_input_request().is_some() || s.reject_overlapping_evaluation_request().is_err() {
        s.request_cancel_handle().cancel();
        let _ = s.finish_cancelled_pending_evaluation_request();
    }
}

pub fn fresh(s: &mut Session) -> Result<(), Rejection> {
    let _fault_check = super::faults::Check::new(s);
    match s.eval_request("1+1") {
        Ok(r) if r.value == Expr::small_integer(2) && r.termination.is_none() => Ok(()),
        _ => Err(Rejection::FreshRequest),
    }
}

// A surfaced sentinel is evidence of an empty queue. It is cancelled before
// another request; no unplanned answer is consumed to make this check pass.
pub fn empty_queue(s: &mut Session) -> Result<(), Rejection> {
    let _fault_check = super::faults::Check::new(s);
    let out: Output = s.eval_request("InputString[\"oracle queue sentinel\"]");
    let empty = matches!(out, Err(ref f) if matches!(&f.error,
        rum_runtime::SessionRequestError::InputRequired { request }
            if request.prompt == "oracle queue sentinel" && request.kind == rum_runtime::RuntimeInputKind::InputString));
    retire(s);
    if !empty {
        return Err(Rejection::QueueNotEmpty);
    }
    fresh(s)
}
