//! A child can move to a new thread between reads. Check the observable
//! language contract independently of VM-specific logical admissions.
use super::*;
use crate::runtime::{EvalTerminationReason, Expr, SessionEvalResponse};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Delivery {
    Queued,
    Waiting,
    Stepped,
}

struct Case {
    setup: &'static str,
    body: &'static str,
    answers: [&'static str; 2],
    value: i64,
}

fn run(
    case: &Case,
    cross_thread: bool,
    route: Delivery,
    cancel: Option<usize>,
    enabled: &crate::runtime::profiling::lease::TestLease,
) -> (SessionEvalResponse, Expr) {
    let mut s = Session::new();
    assert!(s.vm_pause_handle().is_some());
    s.eval_request("out=77").unwrap();
    if !case.setup.is_empty() {
        s.eval_request(case.setup).unwrap();
    }
    support::reset_epoch(enabled);
    s.enable_tracing(true);
    if route == Delivery::Queued {
        assert!(cancel.is_none());
        for reply in case.answers {
            s.queue_input_response(reply);
        }
    }
    if route == Delivery::Stepped {
        s.vm_pause_handle().unwrap().request_pause();
    }
    let mut result = s.eval_request(case.body);
    let mut stops = 0;
    let mut reads = 0;
    let mut prefixes = Vec::new();
    let terminal = loop {
        let wait = match result {
            Ok(r) => break r,
            Err(wait) => wait,
        };
        assert_eq!(engine_support::active(), 0);
        prefixes.push((wait.trace, wait.prints, wait.messages));
        match wait.error {
            SessionRequestError::Paused => {
                assert_eq!(route, Delivery::Stepped);
                stops += 1;
                assert!(stops < 500);
                result = s.resume_paused_vm_request(true);
            }
            SessionRequestError::InputRequired { request } => {
                assert_ne!(route, Delivery::Queued);
                assert_eq!(request.prompt, ["a", "b"][reads]);
                if cancel == Some(reads) {
                    s.request_cancel_handle().cancel();
                    break s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                }
                let answer = case.answers[reads];
                reads += 1;
                if route == Delivery::Stepped {
                    s.vm_pause_handle().unwrap().request_pause();
                }
                if !cross_thread {
                    result = s.resume_eval_request_with_input(answer);
                    continue;
                }
                // Wake on a different thread, preserving caller and profile ownership.
                result = std::thread::scope(|scope| {
                    std::thread::Builder::new()
                        .stack_size(2 * 1024 * 1024)
                        .spawn_scoped(scope, || {
                            enabled.allow_current_thread();
                            assert_eq!(engine_support::active(), 0);
                            let r = s.resume_eval_request_with_input(answer);
                            assert_eq!(engine_support::active(), 0);
                            r
                        })
                        .unwrap()
                        .join()
                        .unwrap()
                });
            }
            e => panic!("{} {route:?} cross_thread={cross_thread}: {e:?}", case.body),
        }
    };
    assert_eq!(
        reads,
        if route == Delivery::Queued {
            0
        } else {
            cancel.unwrap_or(2)
        },
        "{} cross_thread={cross_thread} {route:?} cancel={cancel:?} {terminal:?}",
        case.body
    );
    assert_eq!(stops > 0, route == Delivery::Stepped);
    assert_eq!(
        terminal.termination,
        cancel.map(|_| EvalTerminationReason::Cancelled)
    );
    for (trace, prints, messages) in prefixes {
        assert!(terminal.trace.starts_with(&trace));
        assert!(terminal.prints.starts_with(&prints));
        assert!(terminal.messages.starts_with(&messages));
    }
    assert!(s.pending_input_request().is_none());
    assert!(s.evaluation_stack.is_empty());
    assert_eq!(engine_support::active(), 0);
    Session::logical_profile_test_assert_quiescent();
    let post = s.eval_request("out").unwrap().value;
    if cancel.is_none() {
        assert_eq!(post, Expr::small_integer(case.value));
        assert_eq!(terminal.value, post);
    } else {
        assert_eq!(post, Expr::small_integer(77));
    }
    (terminal, post)
}

#[test]
fn selected_callers_survive_cross_thread_wake_step_and_cancel() {
    let enabled = engine_support::enabled();
    for mode in ["disabled", "lexical", "timing", "cache", "all"] {
        let _flags = Flags::mode(mode);
        for case in [
            Case {
                setup: r#"f[x_] := x+Input["b"]"#,
                body: r#"out=f[Input["a"]]"#,
                answers: ["3", "4"],
                value: 7,
            },
            Case {
                setup: r#"f[x_ /; Input["b"]] := 1+x"#,
                body: r#"out=f[Input["a"]]"#,
                answers: ["6", "True"],
                value: 7,
            },
            Case {
                setup: "",
                body: r#"out=Function[Module[{v=Input["a"]},v+Input["b"]+#]][5]"#,
                answers: ["4", "7"],
                value: 16,
            },
            Case {
                setup: "",
                body: r#"out=Input["a"]"#,
                answers: [r#"1+Input["b"]"#, "4+5"],
                value: 10,
            },
        ] {
            for cancel in [None, Some(0), Some(1)] {
                let reference = run(&case, false, Delivery::Waiting, cancel, enabled.lease());
                for (cross_thread, route) in [
                    (false, Delivery::Queued),
                    (false, Delivery::Stepped),
                    (true, Delivery::Waiting),
                    (true, Delivery::Stepped),
                ] {
                    if route == Delivery::Queued && cancel.is_some() {
                        continue;
                    }
                    let got = run(&case, cross_thread, route, cancel, enabled.lease());
                    assert_eq!(
                        got, reference,
                        "{mode} {} cross_thread={cross_thread} {route:?} cancel={cancel:?}",
                        case.body
                    );
                }
            }
        }
    }
}
