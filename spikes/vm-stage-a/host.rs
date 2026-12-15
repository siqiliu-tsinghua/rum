//! Test hosts for both evaluators. A direct run receives every line up front.

use std::collections::VecDeque;

use rum_core::Expr;
use rum_runtime::{RuntimeInputRequest, Session, SessionEvalResponse, SessionRequestError};

use super::VmResult;
use super::bytecode::Program;
use super::frames::Event;
use super::machine::{Completed, Machine, Outcome};
use super::trace::{align_binders, compare_calls};

fn session() -> Session {
    let mut session = Session::new_legacy_walker();
    assert!(session.vm_pause_handle().is_none());
    rum_stdlib::install_core(&mut session);
    session
}

pub(super) fn program(source: &str) -> VmResult<Program> {
    let expr = session()
        .lower_text(source)
        .map_err(|_| "invalid rum source")?;
    Program::compile(&expr)
}

pub(super) fn compile(source: &str) -> VmResult<Machine> {
    program(source).map(Machine::new)
}

pub(super) fn compare(source: &str, plan: &[(&str, &str)], expected: Expr) -> Completed {
    let mut queued = plan.iter().map(|&(_, answer)| answer).collect();
    let Outcome::Done(direct) = compile(source).unwrap().run(&mut queued).unwrap() else {
        panic!("prequeued VM requested input for {source}");
    };
    assert!(queued.is_empty(), "VM skipped input in {source}");
    assert_eq!(direct.value, expected, "{source}");

    let mut step = compile(source).unwrap().run(&mut VecDeque::new()).unwrap();
    let mut prefix_len = 0;
    for &(prompt, answer) in plan {
        let Outcome::Suspended(paused) = step else {
            panic!("missing VM prompt {prompt:?}")
        };
        assert_eq!(paused.request, RuntimeInputRequest::new(prompt));
        assert_eq!(paused.trace().last(), Some(&Event::Read(prompt.to_owned())));
        assert!(paused.trace().len() > prefix_len);
        assert!(direct.trace.starts_with(paused.trace()), "{source}");
        prefix_len = paused.trace().len();
        step = paused.resume(answer).unwrap();
    }
    let Outcome::Done(resumed) = step else {
        panic!("extra VM pause in {source}")
    };
    assert_eq!(resumed, direct, "{source}");

    let mut reference = runtime_run(source, plan, true);
    let mut resumed_reference = runtime_run(source, plan, false);
    assert_eq!(reference.value, direct.value, "{source}");
    compare_calls(&direct.trace, &reference.trace);
    align_binders(&mut reference.trace);
    align_binders(&mut resumed_reference.trace);
    assert_eq!(reference, resumed_reference, "{source}");
    direct
}

fn runtime_run(source: &str, plan: &[(&str, &str)], prequeue: bool) -> SessionEvalResponse {
    let mut session = session();
    session.enable_tracing(true);
    if prequeue {
        for &(_, answer) in plan {
            session.queue_input_response(answer);
        }
    }
    let mut result = session.eval_request(source);
    if !prequeue {
        for &(prompt, answer) in plan {
            let failure = result.expect_err("expected runtime pause");
            let request = RuntimeInputRequest::new(prompt);
            assert_eq!(
                failure.error,
                SessionRequestError::InputRequired {
                    request: request.clone()
                }
            );
            assert_eq!(session.pending_input_request(), Some(&request));
            result = session.resume_eval_request_with_input(answer);
        }
    }
    let done = result.unwrap();
    assert_eq!(done.termination, None, "{source}");
    assert!(done.messages.is_empty(), "{source}: {:?}", done.messages);
    assert_eq!(session.pending_input_request(), None);
    // Detect a skipped read even for Scan, whose result discards every answer.
    let sentinel = session
        .eval_request("InputString[\"queue sentinel\"]")
        .unwrap_err();
    assert_eq!(
        sentinel.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("queue sentinel")
        }
    );
    session.request_cancel_handle().cancel();
    assert!(
        session
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .is_some()
    );
    assert_eq!(session.pending_input_request(), None);
    done
}
