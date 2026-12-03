use super::observe::{Output, Rejection};
use rum_core::Expr;
use rum_runtime::Session;

pub fn force_requested() -> bool {
    std::env::var("RUM_ORACLE_FORCE_VM").as_deref() == Ok("1")
}

pub fn new() -> Session {
    if force_requested() {
        #[cfg(feature = "suspension-vm")]
        return forced();
        #[cfg(not(feature = "suspension-vm"))]
        panic!("RUM_ORACLE_FORCE_VM=1 requires rum-stdlib's suspension-vm feature");
    }
    walker()
}

pub fn walker() -> Session {
    initialize(Session::new())
}

#[cfg(feature = "suspension-vm")]
pub fn forced() -> Session {
    let session = Session::new_suspension_vm();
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
