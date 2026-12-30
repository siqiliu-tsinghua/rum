//! The original log remains in MemoryInUse[]. The separately published print
//! must consume additional headroom while the resumed guest is running.
use crate::install_core;
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};

fn run(ordered: bool, cancel: bool, bytes: usize, extra: usize, fits: bool) {
    let mut s = Session::new();
    install_core(&mut s);
    let ticket = cancel.then(|| s.request_cancel_handle());
    let waits = r#"InputString["one"]; InputString["two"]"#;
    let probe = format!("result = MemoryConstrained[mark = 1, MemoryInUse[] + {extra}, blocked]");
    let body = if cancel {
        format!("WithCleanup[({waits}), {probe}]")
    } else {
        format!("{waits}; {probe}")
    };
    let source = format!(r#"mark = 0; Print[StringRepeat["x", {bytes}]]; {body}"#);
    let line = "x".repeat(bytes);
    for prompt in ["one", "two"] {
        let wait = match (ordered, prompt) {
            (true, "one") => s.eval_ordered_request(&source).into_outcome(),
            (true, _) => s.resume_eval_ordered_request_with_input("a").into_outcome(),
            (false, "one") => s.eval_request(&source),
            (false, _) => s.resume_eval_request_with_input("a"),
        }
        .unwrap_err();
        assert!(matches!(
            wait.error, SessionRequestError::InputRequired { request } if request.prompt == prompt
        ));
        assert!(wait.messages.is_empty() && wait.trace.is_empty());
        assert!(wait.prints == std::slice::from_ref(&line));
        assert_eq!(s.active_memory_limit(), None);
    }
    if let Some(ticket) = ticket {
        ticket.cancel();
    }
    let done = if ordered {
        s.resume_eval_ordered_request_with_input("b").into_outcome()
    } else {
        s.resume_eval_request_with_input("b")
    }
    .unwrap();
    assert!(done.prints == std::slice::from_ref(&line));
    assert!(done.trace.is_empty());
    assert_eq!(
        done.termination,
        cancel.then_some(EvalTerminationReason::Cancelled)
    );
    assert_eq!(done.messages.len(), usize::from(cancel));
    if cancel {
        assert_eq!(done.messages[0].tag, "cancel");
    }
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.active_memory_limit(), None);
    let observed = s.eval_request("{result,mark}").unwrap().value;
    eprintln!("ordered={ordered} cancel={cancel} bytes={bytes} extra={extra} observed={observed}");
    assert_eq!(
        observed.to_string(),
        if fits {
            "List[1, 1]"
        } else {
            "List[blocked, 0]"
        },
        "ordered={ordered} cancel={cancel} bytes={bytes} extra={extra}"
    );
}

#[test]
fn report_charged_on_resume_before_the_first_constrained_effect() {
    check(false);
}

#[test]
fn report_charged_during_cancellation_cleanup() {
    check(true);
}

fn check(cancel: bool) {
    for ordered in [true, false] {
        run(ordered, cancel, 1, 32768, true);
        run(ordered, cancel, 65536, 131072, true);
        run(ordered, cancel, 65536, 32768, false);
    }
}
