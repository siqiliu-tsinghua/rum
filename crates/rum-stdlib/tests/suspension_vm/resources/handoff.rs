use super::*;
use rum_runtime::EvalTerminationReason;

// A real accounting companion evaluates a guest operand, then appends its
// own consumer. Input parses an expression. Its raw string is never the
// return value of that operand or of the surrounding compound.
const MIXED: &str = r#"
    WithCleanup[
        {11, (Print["before"];
             n=WithCleanup[10*Input["a"]+Input["b"],Print["inner"]];
             Print[n]; n+Input["c"]), 13},
        Print["outer"]]
"#;

fn armed() -> Session {
    let mut s = session(true);
    s.enable_tracing(false);
    let mut limits = s.resource_limits();
    limits.eval_memory_limit = Some(1_000_000_000);
    s.set_resource_limits(limits);
    s
}

fn drive(queued: bool, step: bool, cancel: Option<usize>) -> SessionEvalResponse {
    let mut s = armed();
    let handle = s.vm_pause_handle().unwrap();
    let ticket = s.accept_cancellable_request().unwrap();
    let stop = ticket.cancel_handle();
    let answers = [("a", "2+2"), ("b", "5"), ("c", "7")];
    if queued {
        for (_, reply) in answers {
            s.queue_input_response(reply);
        }
    }
    if step {
        handle.request_pause();
    }
    let mut result = s.eval_accepted_request(ticket, MIXED);
    let shadow = s.accounting_shadow().unwrap();
    let mut steps = 0;
    let mut inputs = 0;
    let done = loop {
        let failure = match result {
            Ok(done) => break done,
            Err(wait) => wait,
        };
        let snapshot = shadow.snapshot();
        assert_eq!(snapshot.live, 0);
        assert_eq!(snapshot.pushes, snapshot.pops);
        if failure.error == SessionRequestError::Paused {
            assert!(step && steps < 256);
            steps += 1;
            result = s.resume_paused_vm_request(true);
            continue;
        }
        assert!(!queued);
        let (prompt, reply) = answers[inputs];
        let request = s.pending_input_request().unwrap();
        assert_eq!(request.prompt, prompt);
        assert_eq!(
            failure.error,
            SessionRequestError::InputRequired {
                request: request.clone()
            }
        );
        if inputs < 2 {
            assert_eq!(failure.prints, ["before"]);
        } else {
            assert_eq!(failure.prints, ["before", "inner", "45"]);
        }
        println!("native handoff prompt={prompt} steps={steps} shadow={snapshot:?}");
        assert!(snapshot.callbacks > 0 && snapshot.suspends > 0);
        if cancel == Some(inputs) {
            stop.cancel();
            break s
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
        }
        inputs += 1;
        if step {
            handle.request_pause();
        }
        result = s.resume_eval_request_with_input(reply);
    };
    let after = shadow.snapshot();
    assert_eq!(after.live, 0);
    assert_eq!(after.pushes, after.pops);
    assert!(after.callbacks > 0);
    assert!(s.pending_input_request().is_none());
    assert_eq!(steps > 0, step);
    if let Some(index) = cancel {
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(inputs, index);
        if index < 2 {
            assert_eq!(done.prints, ["before", "inner", "outer"]);
            assert_eq!(
                s.eval_request("ValueQ[n]").unwrap().value.to_string(),
                "False"
            );
        } else {
            assert_eq!(done.prints, ["before", "inner", "45", "outer"]);
            assert_eq!(s.eval_request("n").unwrap().value, int(45));
        }
    } else {
        assert_eq!(inputs, if queued { 0 } else { 3 });
        assert_eq!(done.value, s.lower_text("{11,52,13}").unwrap());
        assert_eq!(done.prints, ["before", "inner", "45", "outer"]);
        assert!(done.messages.is_empty() && done.termination.is_none());
        if !queued {
            assert_eq!(after.suspends, after.resumes);
        }
    }
    assert_eq!(
        s.eval_request(r#"InputString["empty"]"#).unwrap_err().error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("empty")
        }
    );
    assert_eq!(
        s.resume_eval_request_with_input("ok").unwrap().value,
        text("ok")
    );
    done
}

#[test]
fn parsed_operand_then_native_consumer_resume_once_in_order() {
    let scheduled = drive(false, false, None);
    assert_eq!(scheduled, drive(true, false, None));
    assert_eq!(scheduled, drive(false, true, None));
}

#[test]
fn second_wait_and_cancellation_do_not_duplicate_retirement() {
    for cancel in 0..3 {
        let retired = drive(false, false, Some(cancel));
        assert_eq!(retired, drive(false, true, Some(cancel)));
    }
}

#[test]
fn interactive_revocation_precedes_both_reply_conversion_and_parse() {
    use rum_runtime::{Capability, CapabilityPolicy};
    use std::cell::Cell;
    struct Reply<'a>(&'a Cell<usize>);
    impl From<Reply<'_>> for String {
        fn from(reply: Reply<'_>) -> String {
            reply.0.set(reply.0.get() + 1);
            "seen=17".into()
        }
    }
    for op in ["Input", "InputString"] {
        for compound in [false, true] {
            for allowed in [true, false] {
                let mut s = armed();
                let mut source = format!(r#"{{InputString["first"],{op}["second"]}}"#);
                if compound {
                    source = format!("seen=3; result={source}; result");
                }
                s.eval_request(&source).unwrap_err();
                assert_eq!(s.pending_input_request().unwrap().prompt, "first");
                s.resume_eval_request_with_input("a").unwrap_err();
                assert_eq!(s.pending_input_request().unwrap().prompt, "second");
                s.queue_input_response("untouched");
                if !allowed {
                    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
                }
                let calls = Cell::new(0);
                let done = s.resume_eval_request_with_input(Reply(&calls)).unwrap();
                assert_eq!(calls.get(), usize::from(allowed), "{source}");
                let expected = match (allowed, op) {
                    (false, _) => r#"List["a", $Failed]"#,
                    (true, "Input") => r#"List["a", 17]"#,
                    _ => r#"List["a", "seen=17"]"#,
                };
                assert_eq!(done.value.to_string(), expected);
                assert_eq!(done.messages.len(), usize::from(!allowed));
                if !allowed {
                    assert_eq!(done.messages[0].tag, "sandbox");
                    assert!(done.messages[0].text.starts_with(op));
                }
                s.set_capability_policy(CapabilityPolicy::unrestricted());
                assert_eq!(
                    s.eval_request("InputString[]").unwrap().value,
                    text("untouched")
                );
                let seen = s.eval_request("seen").unwrap().value;
                if allowed && op == "Input" {
                    assert_eq!(seen, int(17));
                } else if compound {
                    assert_eq!(seen, int(3));
                } else {
                    assert_eq!(seen.to_string(), "seen");
                }
                println!(
                    "reply {op} compound={compound} allowed={allowed} conversions={}",
                    calls.get()
                );
            }
        }
    }
}
