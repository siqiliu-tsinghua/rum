use super::{Run, exercise};
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Queued,
    Waiting,
    Stepped,
}

struct Case {
    source: &'static str,
    value: &'static str,
    messages: &'static [&'static str],
    prints: &'static [&'static str],
    // Completed Part, completed First, waiting First.
    before: (u64, u64, u64),
    total: (u64, u64),
}

impl Run<'_> {
    fn compare(&self, case: Case) {
        let source = case.source;
        let mut waiting = None;
        for route in [Route::Waiting, Route::Stepped, Route::Queued] {
            let mut s = self.session();
            if route == Route::Queued {
                s.queue_input_response("3");
            }
            if route == Route::Stepped {
                s.vm_pause_handle().unwrap().request_pause();
            }
            let mut response = s.eval_request(source);
            let mut pauses = 0;
            let mut waits = Vec::new();
            let done = loop {
                let wait = match response {
                    Ok(done) => break done,
                    Err(wait) => wait,
                };
                if wait.error == SessionRequestError::Paused {
                    assert_eq!(route, Route::Stepped);
                    pauses += 1;
                    assert!(pauses < 512, "{source}");
                    response = s.resume_paused_vm_request(true);
                } else {
                    assert_ne!(route, Route::Queued);
                    assert!(
                        matches!(&wait.error,SessionRequestError::InputRequired{request} if request.prompt=="go"),
                        "{source} {wait:?}"
                    );
                    assert!(waits.is_empty(), "{source}");
                    // An enclosing call may still be waiting for its child.
                    // Every completed selector must already have closed.
                    self.counts(source, case.before.0, case.before.1, case.before.2);
                    waits.push(wait);
                    if route == Route::Stepped {
                        s.vm_pause_handle().unwrap().request_pause();
                    }
                    response = s.resume_eval_request_with_input("3");
                }
            };
            assert_eq!(pauses > 0, route == Route::Stepped);
            assert_eq!(waits.len(), usize::from(route != Route::Queued));
            assert!(s.pending_input_request().is_none());
            assert_eq!(done.termination, None);
            assert_eq!(done.value.to_string(), case.value, "{source} {route:?}");
            assert_eq!(done.prints, case.prints, "{source} {route:?}");
            assert_eq!(
                done.messages
                    .iter()
                    .map(|m| m.tag.as_str())
                    .collect::<Vec<_>>(),
                case.messages,
                "{source} {route:?}"
            );
            self.finished(source, case.total.0, case.total.1);
            let mut phases = Session::logical_profile_test_rows();
            phases.sort_unstable();
            if let Some((expected, prefix, profile)) = &waiting {
                assert_eq!(expected, &done, "{source} {route:?}");
                if route == Route::Stepped {
                    assert_eq!(prefix, &waits);
                }
                assert_eq!(profile, &phases, "{source} {route:?}");
            } else {
                waiting = Some((done, waits, phases));
            }
        }
    }
}

#[test]
fn settled_selection_resume() {
    exercise("lifecycle::settled_selection_resume", |run| {
        run.compare(Case {
            source: r#"{Quiet[{1}[[3]]],(Print[7];InputString["go"])}"#,
            value: r#"List[Part[List[1], 3], "3"]"#,
            prints: &["7"],
            messages: &[],
            before: (1, 0, 0),
            total: (1, 0),
        });
        run.compare(Case {
            source: r#"Quiet[Part[{1},(Print[7];Input["go"])]]"#,
            value: "Part[List[1], 3]",
            prints: &["7"],
            messages: &[],
            before: (0, 0, 0),
            total: (1, 0),
        });
        run.compare(Case {
            source: r#"{First[LazyTake[LazyRange[],0]],(InputString["go"];Print[8];0)}"#,
            value: "List[First[List[]], 0]",
            prints: &["8"],
            messages: &["nofirst"],
            before: (0, 1, 0),
            total: (0, 1),
        });
        run.compare(Case {
            source: r#"{Quiet[Part[{1},idx]],(InputString["go"];idx=1)}"#,
            value: "List[1, 1]",
            prints: &[],
            messages: &[],
            before: (1, 0, 0),
            total: (2, 0),
        });
        run.compare(Case{
            source:r#"EvaluationData[{Quiet[{1}[[3]]],{1}[[3]],InputString["go"]},{"Result","Messages"}]"#,
            value:r#"Association[Rule["Result", List[Part[List[1], 3], Part[List[1], 3], "3"]], Rule["Messages", List[Part::partw]]]"#,
            prints:&[], messages:&[], before:(2,0,0), total:(2,0),
        });
        run.compare(Case {
            source: r#"Quiet[Check[Part[{1},3],(Print[7];Input["go"])]]"#,
            value: "3",
            prints: &["7"],
            messages: &[],
            before: (1, 0, 0),
            total: (1, 0),
        });
        run.compare(Case{
            source:r#"First[LazySelect[Function[x,(Print[8];InputString["go"];True)],LazyMap[Function[z,Quiet[Part[{1},3]]],LazyRange[]]]]"#,
            value:"Part[List[1], 3]",
            prints:&["8"], messages:&[], before:(1,0,1), total:(1,1),
        });
        run.compare(Case {
            source: r#"f[x_]:={x,InputString["go"],x};f[Quiet[Part[{1},3]]]"#,
            value: r#"List[Part[List[1], 3], "3", Part[List[1], 3]]"#,
            prints: &[],
            messages: &[],
            before: (1, 0, 0),
            total: (1, 0),
        });
    });
}

// S9 director 23, 25, 27 and 29 also pin the complete paused and
// queued transcripts. Count the calls independently of those digests.
#[test]
fn settled_selection_final_part_after_input() {
    exercise(
        "lifecycle::settled_selection_final_part_after_input",
        |run| {
            for source in [
                r#"Check[(InputString["go"]; {1}[[3]]), 9]"#,
                r#"Check[(InputString["go"]; {1}[[3]]), 9, Part::partw]"#,
            ] {
                run.compare(Case {
                    source,
                    value: "9",
                    prints: &[],
                    messages: &["partw"],
                    before: (0, 0, 0),
                    total: (1, 0),
                });
            }
            run.compare(Case {
                source: r#"{1}[[3]]; Check[(InputString["go"]; {1}[[3]]), 9]"#,
                value: "9",
                prints: &[],
                messages: &["partw", "partw"],
                before: (1, 0, 0),
                total: (2, 0),
            });
            run.compare(Case {
                source: r#"Quiet[(InputString["go"]; {1}[[3]])]"#,
                value: "Part[List[1], 3]",
                prints: &[],
                messages: &[],
                before: (0, 0, 0),
                total: (1, 0),
            });
        },
    );
}

#[test]
fn settled_selection_parked_condition() {
    exercise("lifecycle::settled_selection_parked_condition", |run| {
        run.compare(Case {
            source: r#"g=False;f[x_]/;If[g,True,(Print[7];InputString["go"];g=True;False)]:=1;Quiet[Part[{1},f[zz]]]"#,
            value: "1", prints:&["7"],messages:&[],before:(0,0,0),total:(2,0),
        });
        run.compare(Case {
            source: r#"f[x_]/;If[TrueQ[ok],True,(Print[7];InputString["go"];False)]:=1;{Quiet[Part[{1},f[zz]]],ok=True}"#,
            value: "List[1, True]", prints:&["7"],messages:&[],before:(0,0,0),total:(2,0),
        });
        run.compare(Case {
            source: r#"f[x_]/;ready[x]:=1;{Quiet[Part[{1},f[zz]]],(InputString["go"];ready[zz]=True)}"#,
            value: "List[1, True]", prints:&[],messages:&[],before:(1,0,0),total:(2,0),
        });
    });
}

#[test]
fn settled_selection_retirement() {
    exercise("lifecycle::settled_selection_retirement", |run| {
        const SOURCE: &str = r#"x={Quiet[{1}[[3]]],(Print[7];InputString["go"])}"#;
        for cancel in [false, true] {
            let mut s = run.session();
            let wait = s.eval_request(SOURCE).unwrap_err();
            assert!(
                matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt=="go")
            );
            assert_eq!(wait.prints, ["7"]);
            assert!(wait.messages.is_empty());
            run.counts(SOURCE, 1, 0, 0);
            let before = Session::logical_profile_test_rows();
            let after;
            if cancel {
                s.request_cancel_handle().cancel();
                let done = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
                assert_eq!(done.prints, ["7"]);
                assert!(s.pending_input_request().is_none());
                run.finished(SOURCE, 1, 0);
                after = Session::logical_profile_test_rows();
                assert_eq!(s.eval_request("x").unwrap().value.to_string(), "x");
                assert_eq!(s.eval_request("{1}[[3]]").unwrap().messages.len(), 1);
                run.finished(SOURCE, 2, 0);
            } else {
                drop(s);
                run.finished(SOURCE, 1, 0);
                after = Session::logical_profile_test_rows();
            }
            for (key, mut expected) in before {
                let open = expected[9];
                if open == 0 {
                    continue;
                }
                expected[9] = 0;
                expected[0] += open;
                if cancel {
                    expected[2] += open;
                    expected[7] += open;
                } else {
                    expected[8] += open;
                }
                let actual = after.iter().find(|(k, _)| k == &key).unwrap();
                assert_eq!(actual.1, expected, "{key} cancel={cancel}");
            }
        }
    });
}

#[test]
fn settled_selection_earlier_argument_resume() {
    exercise(
        "lifecycle::settled_selection_earlier_argument_resume",
        |run| {
            run.compare(Case {
                source: r#"Quiet[Part[{{1}},idx,(Print[8];idx=1;InputString["go"];1)]]"#,
                value: "1",
                prints: &["8"],
                messages: &[],
                before: (0, 0, 0),
                total: (2, 0),
            });
        },
    );
}
