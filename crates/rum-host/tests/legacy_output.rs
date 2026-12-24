//! A downstream consumer using only the original API. Keep record literals
//! and exhaustive patterns here. This file also compiles against the base.
use rum_host::*;
use rum_runtime::{
    AcceptRequestError, EvalOutcome, EvalTerminationReason, RuntimeInputKind, RuntimeInputRequest,
    RuntimeMessage, Session, SessionEvalResponse, SessionRequestError, SessionRequestFailure,
    TraceEvent,
};

const SOURCE: &str = r#"Print["a"];Message[General::stop];Print["b"];7"#;

#[test]
fn host_records_and_grouped_outputs_remain_constructible() {
    let mut host = HostSession::new();
    let request = HostEvalRequest {
        source: SOURCE.into(),
    };
    let HostEvalOutcome::Success(done) = host.eval(request) else {
        panic!("expected value")
    };
    let message = HostMessage {
        symbol: "General".into(),
        tag: "stop".into(),
        text: "message emitted".into(),
    };
    let outputs = done
        .outputs
        .iter()
        .map(|entry| {
            let kind = match entry.kind {
                HostStructuredOutputKind::Result => "value",
                HostStructuredOutputKind::Message => "message",
                HostStructuredOutputKind::Print => "print",
                HostStructuredOutputKind::Trace => "trace",
            };
            (kind, entry.text.as_str())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        outputs,
        [
            ("print", "a"),
            ("print", "b"),
            ("message", "General::stop: message emitted"),
            ("value", "7")
        ]
    );
    let expected = HostEvalSuccess {
        value: HostValue {
            text: "7".into(),
            typed: HostTyped::Integer(7),
        },
        termination: None,
        messages: vec![message],
        prints: vec!["a".into(), "b".into()],
        trace: vec![],
        outputs: done
            .outputs
            .iter()
            .map(|o| HostStructuredOutput {
                kind: o.kind,
                text: o.text.clone(),
            })
            .collect(),
    };
    assert_eq!(done, expected);
    let wait = HostInputSuspension {
        request: HostInputRequest {
            kind: HostInputKind::InputString,
            prompt: "one".into(),
            password: false,
        },
        messages: vec![],
        prints: vec![],
        trace: vec![],
        outputs: vec![],
    };
    assert_eq!(
        host.eval(r#"InputString["one"]"#),
        HostEvalOutcome::InputRequired(wait)
    );
    let rejected = match host.eval("7") {
        HostEvalOutcome::Failure(f) => f,
        HostEvalOutcome::InputRequired(_) | HostEvalOutcome::Success(_) => panic!("overlap"),
    };
    assert_eq!(
        rejected,
        HostFailure {
            code: HostFailureCode::Other,
            message: rejected.message.clone(),
            exit_status: None,
            syntax_rendered: None,
            messages: vec![],
            prints: vec![],
            trace: vec![],
            outputs: vec![],
        }
    );
    assert!(matches!(
        host.resume_with_input("ok"),
        HostEvalOutcome::Success(_)
    ));
    assert!(
        matches!(host.call("Plus", &[HostTyped::Integer(7)]), HostEvalOutcome::Success(v) if v.value == done.value)
    );
    assert_eq!(
        host.eval_script(SOURCE),
        HostEvalOutcome::Success(done.clone())
    );

    let mut vm = HostSession::builder().build_suspension_vm();
    vm.pause_handle().request_pause();
    let mut step = vm.eval(SOURCE);
    loop {
        match step {
            HostVmOutcome::Paused {
                messages,
                prints,
                trace,
                outputs,
            } => {
                assert_eq!(outputs.len(), messages.len() + prints.len() + trace.len());
                step = vm.step();
            }
            HostVmOutcome::Evaluation(result) => {
                assert_eq!(result, HostEvalOutcome::Success(done));
                break;
            }
        }
    }
}

#[test]
fn runtime_records_and_original_ticket_retirement_still_work() {
    let mut s = Session::new();
    rum_stdlib::install_core(&mut s);
    let value = s.lower_request("7").unwrap().expr;
    let raw = EvalOutcome {
        value,
        termination: None,
        prints: vec!["a".into(), "b".into()],
        messages: vec![RuntimeMessage {
            symbol: "General".into(),
            tag: "stop".into(),
            text: "message emitted".into(),
        }],
    };
    assert_eq!(s.eval_text(SOURCE).unwrap(), raw);
    let response = SessionEvalResponse {
        value: raw.value,
        termination: raw.termination,
        prints: raw.prints,
        messages: raw.messages,
        trace: vec![],
    };
    let expr = s.lower_request(SOURCE).unwrap().expr;
    assert_eq!(s.eval_expr_request(expr).unwrap(), response);
    assert_eq!(s.eval_script_request(SOURCE).unwrap(), response);
    let ticket = s.accept_cancellable_request().unwrap();
    let cancel = ticket.cancel_handle();
    let wait = s
        .eval_accepted_request(ticket, r#"InputString["one"]"#)
        .unwrap_err();
    assert_eq!(
        wait,
        SessionRequestFailure {
            error: SessionRequestError::InputRequired {
                request: RuntimeInputRequest {
                    kind: RuntimeInputKind::InputString,
                    prompt: "one".into(),
                    password: false
                }
            },
            prints: vec![],
            messages: vec![],
            trace: vec![],
        }
    );
    cancel.cancel();
    assert_eq!(
        s.eval_request("7").unwrap().termination,
        Some(EvalTerminationReason::Cancelled)
    );
    assert_eq!(s.eval_request(SOURCE).unwrap(), response);
}

// No wildcard arms. Adding a variant to these enums breaks downstream builds.
const _: fn(HostFailureCode) = |code| {
    use HostFailureCode::*;
    match code {
        Panic
        | Poisoned
        | Syntax
        | InvalidInteger
        | Io
        | LoadPathNotFound
        | EvaluationCycleDetected
        | RecursionLimitExceeded
        | MatchRecursionLimitExceeded
        | Cancelled
        | TimeConstraintExceeded
        | MemoryConstraintExceeded
        | GeneratedElementLimitExceeded
        | IntegerWorkLimitExceeded
        | IterationWorkLimitExceeded
        | IterationLimitExceeded
        | EvaluationPassLimitExceeded
        | Exit
        | Other
        | NestedEvaluationInputBoundary => {}
    }
};
const _: fn(SessionRequestError) = |error| {
    use SessionRequestError::*;
    match error {
        ContinuationSlotMismatch {
            expected: _,
            got: _,
        }
        | Syntax(_)
        | InvalidInteger { literal: _ }
        | Io {
            path: _,
            message: _,
        }
        | LoadPathNotFound {
            target: _,
            searched: _,
        }
        | EvaluationCycleDetected { expr: _ }
        | RecursionLimitExceeded { limit: _ }
        | StackLimitExceeded { limit: _ }
        | MatchRecursionLimitExceeded { limit: _ }
        | Cancelled
        | TimeConstraintExceeded
        | MemoryConstraintExceeded { limit: _ }
        | GeneratedElementLimitExceeded { limit: _ }
        | IntegerWorkLimitExceeded { limit: _ }
        | IterationWorkLimitExceeded { limit: _ }
        | IterationLimitExceeded { limit: _ }
        | EvaluationPassLimitExceeded { limit: _ }
        | Exit { code: _ }
        | Paused
        | InputRequired { request: _ }
        | Other { message: _ }
        | NestedEvaluationInputBoundary => {}
    }
};

const _: fn(AcceptRequestError, RuntimeInputKind, HostInputKind) = |e, r, h| {
    let AcceptRequestError::RequestAlreadyAccepted = e;
    match r {
        RuntimeInputKind::Input | RuntimeInputKind::InputString => {}
    }
    match h {
        HostInputKind::Input | HostInputKind::InputString => {}
    }
};

macro_rules! termination_kinds {
    ($kind:ident) => {
        const _: fn($kind) = |reason| {
            use $kind::*;
            match reason {
                Cancelled
                | TimeConstraint
                | MemoryLimit
                | RecursionLimit
                | StackLimit
                | PatternMatchRecursionLimit
                | IterationLimit
                | GeneratedElementLimit
                | IntegerWorkLimit
                | IterationWorkLimit => {}
            }
        };
    };
}
termination_kinds!(HostTerminationReason);
termination_kinds!(EvalTerminationReason);

macro_rules! trace_kinds {
    ($kind:ident) => {
        const _: fn($kind) = |event| {
            use $kind::*;
            match event {
                EvaluationPass {
                    before: _,
                    after: _,
                }
                | DefinitionStored {
                    symbol: _,
                    kind: _,
                    value: _,
                }
                | RuleApplied {
                    source: _,
                    input: _,
                    rule: _,
                    result: _,
                } => {}
            }
        };
    };
}
trace_kinds!(TraceEvent);
trace_kinds!(HostTraceEvent);
