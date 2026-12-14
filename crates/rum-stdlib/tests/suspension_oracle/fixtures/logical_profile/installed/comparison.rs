//! In the forced lane require an independent walker. Check prefixes at each
//! actual read as well as the complete response and the attempted store.
use super::{Expr, Session, SessionRequestError};
use crate::oracle::support::session;
use rum_runtime::{
    EvalTerminationReason, LogicalProfileTestLease, SessionEvalResponse, SessionRequestFailure,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Route {
    Queued,
    Waiting,
    Stepped,
}

struct Case {
    source: &'static str,
    replies: [&'static str; 2],
    value: i64,
    prints: &'static [&'static str],
}

fn run(
    case: &Case,
    mut s: Session,
    route: Route,
    cancel: Option<usize>,
    lease: &LogicalProfileTestLease,
) -> (SessionEvalResponse, Vec<SessionRequestFailure>, Expr) {
    s.eval_request(r#"out=77; f[x_]:=(Print[x];Return[x+Input["b"]])"#)
        .unwrap();
    rum_runtime::test_logical_profile_reset(lease);
    s.enable_tracing(true);
    if route == Route::Queued {
        for reply in case.replies {
            s.queue_input_response(reply);
        }
    }
    if route == Route::Stepped {
        s.vm_pause_handle().unwrap().request_pause();
    }
    let mut result = s.eval_request(case.source);
    let mut waits = Vec::new();
    let mut stops = 0;
    let done = loop {
        let wait = match result {
            Ok(done) => break done,
            Err(wait) => wait,
        };
        if wait.error == SessionRequestError::Paused {
            assert_eq!(route, Route::Stepped);
            stops += 1;
            assert!(stops < 512);
            result = s.resume_paused_vm_request(true);
            continue;
        }
        let index = waits.len();
        assert_ne!(route, Route::Queued);
        assert!(
            matches!(&wait.error,SessionRequestError::InputRequired{request} if request.prompt==["a","b"][index]),
            "{} {wait:?}",
            case.source
        );
        waits.push(wait);
        if cancel == Some(index) {
            s.request_cancel_handle().cancel();
            break s
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
        }
        if route == Route::Stepped {
            s.vm_pause_handle().unwrap().request_pause();
        }
        result = s.resume_eval_request_with_input(case.replies[index]);
    };
    assert_eq!(stops > 0, route == Route::Stepped);
    assert_eq!(
        waits.len(),
        if route == Route::Queued {
            0
        } else {
            cancel.map_or(2, |i| i + 1)
        }
    );
    assert_eq!(
        done.termination,
        cancel.map(|_| EvalTerminationReason::Cancelled)
    );
    assert!(s.pending_input_request().is_none());
    Session::logical_profile_test_assert_quiescent();
    let out = s.eval_request("out").unwrap().value;
    if cancel.is_some() {
        assert_eq!(out, Expr::small_integer(77));
    } else {
        assert_eq!(out, Expr::small_integer(case.value));
        assert_eq!(done.value, out);
        assert_eq!(done.prints, case.prints);
        assert!(done.messages.is_empty());
    }
    (done, waits, out)
}

pub(super) fn check(lease: &LogicalProfileTestLease) {
    for case in [
        Case {
            source: r#"out=f[Input["a"]]"#,
            replies: ["3", "4"],
            value: 7,
            prints: &["3"],
        },
        Case {
            source: r#"out=Plus[Input["a"],Input["b"]]"#,
            replies: ["3", "9"],
            value: 12,
            prints: &[],
        },
        Case {
            source: r#"out=Total[{Input["a"],Input["b"]}]"#,
            replies: ["3", "9"],
            value: 12,
            prints: &[],
        },
        Case {
            source: r#"out=(y:=3+Input["b"];Input["a"])"#,
            replies: ["y+1", "4"],
            value: 8,
            prints: &[],
        },
        Case {
            source: r#"out=Catch[Print[Input["a"]];Throw[Input["b"]]]"#,
            replies: ["5", "8"],
            value: 8,
            prints: &["5"],
        },
        Case {
            source: r#"out=(While[Input["a"],Print[1]];Input["b"])"#,
            replies: ["False", "4"],
            value: 4,
            prints: &[],
        },
        Case {
            source: r#"out=Input["a"]"#,
            replies: [r#"1+Input["b"]"#, "3+4"],
            value: 8,
            prints: &[],
        },
        Case {
            source: r#"out=Length[Trace[CompoundExpression[1,2,3,4,5,6,Input["a"],73],_Integer,0]]"#,
            replies: [r#"Input["b"]"#, "1+1"],
            value: 3,
            prints: &[],
        },
        Case {
            source: r#"out=Length[TraceDetail[CompoundExpression[1,2,3,4,5,6,Input["a"],73],{_Plus,_Input}]]"#,
            replies: [r#"Input["b"]"#, "1+1"],
            value: 2,
            prints: &[],
        },
        Case {
            source: r#"out=TracePrint[CompoundExpression[1,2,3,4,5,6,Input["a"],73],_Integer,0]"#,
            replies: [r#"Input["b"]"#, "1+1"],
            value: 73,
            prints: &["    2", "  2", "2", "73"],
        },
        Case {
            source: r#"out=Fold[Function[{u,v},u+Input[v]],5,{"a","b"}]"#,
            replies: ["3", "4"],
            value: 12,
            prints: &[],
        },
    ] {
        for cancel in [None, Some(0), Some(1)] {
            let mut paused = None;
            for route in [Route::Waiting, Route::Stepped, Route::Queued] {
                if route == Route::Queued && cancel.is_some() {
                    continue;
                }
                let vm = session::new();
                assert!(vm.vm_pause_handle().is_some());
                let got = run(&case, vm, route, cancel, lease);
                if route != Route::Stepped {
                    let base = session::walker();
                    assert!(base.vm_pause_handle().is_none());
                    let walk = run(&case, base, route, cancel, lease);
                    assert_eq!(walk, got, "{} {route:?} cancel={cancel:?}", case.source);
                }
                if let Some((done, waits, post)) = &paused {
                    assert_eq!(done, &got.0, "{} {route:?}", case.source);
                    assert_eq!(post, &got.2);
                    if route == Route::Stepped {
                        assert_eq!(waits, &got.1);
                    }
                } else {
                    paused = Some(got);
                }
            }
        }
    }
    println!("installed VM and walker matched at each read, cancellation and terminal");
}
