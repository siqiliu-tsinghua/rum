//! These cases use the installed catalog, including the diagnostic policy.
use rum_core::Expr;
use rum_runtime::{Session, SessionRequestError};

mod comparison;
mod inventory;
mod lifecycle;
mod pauses;

#[test]
fn installed_vm_control_and_diagnostics() {
    if let Ok(mode) = std::env::var("RUM_LP01_CHILD") {
        run(&mode);
        return;
    }
    let executable = std::env::current_exe().unwrap();
    for mode in ["disabled", "lexical", "timing", "cache", "all"] {
        let output = super::command(
            &executable,
            mode,
            "oracle::fixtures::logical_profile::installed::installed_vm_control_and_diagnostics",
        )
        .output()
        .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            output.status.success() && stdout.contains("test result: ok. 1 passed"),
            "{mode} {stdout} {stderr}"
        );
        println!("installed VM {mode} checked outcomes, prompts, stepping and diagnostic policy");
        let lines = stderr
            .lines()
            .filter(|l| l.starts_with("rum-profile schema-v2 "))
            .collect::<Vec<_>>();
        let headers = stderr
            .lines()
            .filter(|l| l.starts_with("rum-profile lexical snapshot label="))
            .collect::<Vec<_>>();
        if mode == "disabled" {
            assert!(lines.is_empty() && headers.is_empty());
        } else {
            assert_eq!(lines.len(), 2, "{stderr}");
            assert_eq!(headers.len(), 2, "{stderr}");
            let mut offset = 0;
            for ((line, header), label) in lines.iter().zip(headers).zip(["snapshot", "installed"])
            {
                assert!(line.contains(&format!(r#""label","{label}""#)));
                assert!(line.contains(r#""validity","valid""#));
                assert_eq!(
                    header,
                    format!("rum-profile lexical snapshot label={label}")
                );
                offset += stderr[offset..].find(*line).unwrap() + line.len();
                offset += stderr[offset..].find(header).unwrap() + header.len();
            }
        }
    }
}

fn session() -> Session {
    let mut s = Session::new_suspension_vm();
    rum_stdlib::install_core(&mut s);
    assert!(s.vm_pause_handle().is_some());
    s
}

type Counts = [u64; 10];

fn check(name: &str, mode: &str, rows: &[(String, Counts)]) {
    if mode == "disabled" {
        assert!(rows.is_empty(), "{name} {rows:?}");
        return;
    }
    let check_row = |needle: &str, expected: Counts| {
        let hits = rows
            .iter()
            .filter(|(key, _)| key.contains(needle))
            .collect::<Vec<_>>();
        assert_eq!(hits.len(), 1, "{mode} {name} {needle} {rows:?}");
        assert_eq!(hits[0].1, expected, "{mode} {name} {needle}");
    };
    let phase = |key: &str, counts| check_row(&format!("phase: \"{key}\""), counts);
    let ok = |n| [n, n, 0, 0, 0, 0, 0, 0, 0, 0];
    let some = [1, 1, 0, 1, 0, 0, 0, 0, 0, 0];
    let returned = [1, 0, 1, 0, 0, 1, 0, 0, 0, 0];
    let thrown = [1, 0, 1, 0, 0, 0, 1, 0, 0, 0];
    for (key, counts) in rows {
        assert_eq!(counts[0], counts[1] + counts[2], "{key}");
        assert_eq!(counts[7..], [0; 3], "{key}");
    }
    match name {
        "definition" | "function" => {
            let definition = name == "definition";
            let root = if definition {
                "definition.rhs"
            } else {
                "function.apply"
            };
            phase(&format!("{root}.evaluate"), returned);
            if definition {
                phase("definition.rhs.total", ok(1));
                check_row("index: 1 }", some);
            } else {
                phase("call.stage.function", some);
            }
            let snapshot = rum_runtime::test_logical_profile_snapshot();
            let source = if definition && matches!(mode, "all" | "cache") {
                "f"
            } else {
                "-"
            };
            let key = format!("runtime|{root}.finish|{source}");
            assert_eq!(
                snapshot
                    .logical
                    .get(&key)
                    .unwrap_or_else(|| panic!("missing {key}")),
                &returned[..7],
                "{key}"
            );
            if matches!(mode, "timing" | "all") {
                check_row("name: \"Return\"", returned);
            }
        }
        "Plus" | "Total" => {
            // Each Input prepares one prompt. Total also prepares the
            // list and evaluates the Plus produced by total_tail.
            let (calls, args) = if name == "Plus" { (3, 4) } else { (5, 7) };
            phase("prepare_arguments.total", ok(calls));
            phase("prepare_arguments.evaluate_arg", ok(args));
        }
        "while" => {
            for suffix in ["evaluate", "suspend"] {
                phase(&format!("while.test.{suffix}"), ok(2));
                phase(&format!("while.body.{suffix}"), ok(1));
            }
        }
        "catch" => {
            phase("catch.body.evaluate", thrown);
            phase("catch.resume_after_body", thrown);
            phase("catch.eval.total", ok(1));
            for key in ["compound.item.evaluate", "compound.item.suspend"] {
                phase(key, [2, 1, 1, 0, 0, 0, 1, 0, 0, 0]);
            }
        }
        "compound" => {
            for key in ["compound.item.evaluate", "compound.item.suspend"] {
                phase(key, ok(3));
            }
        }
        _ => panic!("unknown profile fixture {name}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Queued,
    Waiting,
    Stepped,
}

fn run(mode: &str) {
    let lease = Session::logical_profile_test_acquire();
    inventory::check(mode, &lease);
    if crate::oracle::support::session::force_requested() {
        comparison::check(&lease);
    }
    for (name, setup, subject, answers, expected) in [
        (
            "definition",
            "f[0]:=99; f[x_]:=Return[Input[\"rhs\"]+x]",
            "f[3]",
            &[("rhs", "4")][..],
            "7",
        ),
        (
            "function",
            "",
            "Function[Return[Input[\"arg\"]+#]][5]",
            &[("arg", "4")][..],
            "9",
        ),
        (
            "Plus",
            "",
            r#"Plus[Input["one"],Input["two"]]"#,
            &[("one", "3"), ("two", "9")][..],
            "12",
        ),
        (
            "Total",
            "",
            r#"Total[{Input["one"],Input["two"]}]"#,
            &[("one", "3"), ("two", "9")][..],
            "12",
        ),
        (
            "while",
            "",
            "While[Input[\"test\"],Input[\"body\"]]",
            &[("test", "True"), ("body", "2"), ("test", "False")][..],
            "Null",
        ),
        (
            "catch",
            "",
            "Catch[Input[\"one\"];Throw[Input[\"two\"]]]",
            &[("one", "3"), ("two", "9")][..],
            "9",
        ),
        (
            "compound",
            "",
            "Input[\"one\"];Input[\"two\"];19",
            &[("one", "3"), ("two", "9")][..],
            "19",
        ),
    ] {
        let mut reference = None;
        for route in [Route::Queued, Route::Waiting, Route::Stepped] {
            let mut s = session();
            if !setup.is_empty() {
                s.eval_request(setup).unwrap();
            }
            s.enable_tracing(true);
            let mut replies = answers.iter();
            if route == Route::Queued {
                for &(_, reply) in &mut replies {
                    s.queue_input_response(reply);
                }
            } else if route == Route::Stepped {
                s.vm_pause_handle().unwrap().request_pause();
            }
            rum_runtime::test_logical_profile_reset(&lease);
            let mut result = s.eval_request(subject);
            let mut steps = 0;
            let mut prefixes = Vec::new();
            let done = loop {
                match result {
                    Ok(done) => break done,
                    Err(wait) => {
                        prefixes.push((wait.trace, wait.messages, wait.prints));
                        result = match wait.error {
                            SessionRequestError::Paused if route == Route::Stepped => {
                                steps += 1;
                                assert!(steps < 512, "{name} stuck");
                                s.resume_paused_vm_request(true)
                            }
                            SessionRequestError::InputRequired { request } => {
                                let &(prompt, answer) = replies.next().expect("unexpected read");
                                assert_eq!(request.prompt, prompt);
                                if route == Route::Stepped {
                                    s.vm_pause_handle().unwrap().request_pause();
                                }
                                s.resume_eval_request_with_input(answer)
                            }
                            other => panic!("{mode} {name} {route:?} {other:?}"),
                        };
                    }
                }
            };
            assert!(replies.next().is_none());
            assert!(s.pending_input_request().is_none());
            assert_eq!(steps > 1, route == Route::Stepped);
            assert_eq!(done.termination, None);
            assert_eq!(done.value, s.lower_text(expected).unwrap(), "{name} {mode}");
            for (trace, messages, prints) in prefixes {
                assert!(done.trace.starts_with(&trace));
                assert!(done.messages.starts_with(&messages));
                assert!(done.prints.starts_with(&prints));
            }
            let mut rows = Session::logical_profile_test_rows();
            rows.sort();
            check(name, mode, &rows);
            pauses::terminal(name, mode, route != Route::Queued);
            Session::logical_profile_test_assert_quiescent();
            let outcome = (done.value, done.trace, done.messages, done.prints, rows);
            if let Some(ref direct) = reference {
                assert_eq!(&outcome, direct, "{mode} {name} {route:?}");
            } else {
                reference = Some(outcome);
            }
        }
    }
    lifecycle::check(mode, &lease);
}
