use super::*;
use crate::runtime::vm::reconstruct::probe::exact::observe;
use std::time::{Duration, Instant};

fn exact_session() -> Session {
    let mut s = session();
    test_builtins::register_test_rewrite_builtins(&mut s);
    s
}

fn query(width: usize, hit: bool) -> String {
    let args = (1..=width)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let subject = if hit {
        args.clone()
    } else {
        args.replacen('1', "0", 1)
    };
    format!("MatchQ[gMicroWideMatcher[{subject}],gMicroWideMatcher[{args}]]")
}

#[test]
fn panel_hits_and_same_arity_misses_issue_exact() {
    let _entry = NativeStackEntry::enter();
    let mut s = exact_session();
    for width in [4, 800, 1600] {
        for hit in [false, true] {
            let (value, log) = observe(None, None, || run(&mut s, &query(width, hit)));
            assert_eq!(value, system_expr(if hit { "True" } else { "False" }));
            assert_eq!(log.raw, [true]);
            assert_eq!(log.admissions, 1, "width={width} hit={hit}");
        }
    }
}

#[test]
fn nested_subjects_preserve_exact_polls_and_require_equal_arity() {
    let _entry = NativeStackEntry::enter();
    let width = 1;
    for ordinary in [true, false] {
        let mut s = exact_session();
        let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
        let (value, log) = observe(None, None, || run(&mut s, "MatchQ[g[h[1]],g[1]]"));
        assert_eq!(value, system_expr("False"));
        assert_eq!(log.raw, [!ordinary]);
        assert_eq!(log.admissions, usize::from(!ordinary));
        assert_eq!(log.polls, [width + 3]);
    }

    // Without the arity check, zip would ignore h[2] and report a match.
    let mut s = exact_session();
    let (value, log) = observe(None, None, || run(&mut s, "MatchQ[g[1,h[2]],g[1]]"));
    assert_eq!(value, system_expr("False"));
    assert_eq!(log.raw, [true]);
    assert_eq!(log.admissions, 0);
}

#[test]
fn checked_turns_match_the_ordinary_interval_across_instruction_batches() {
    let _entry = NativeStackEntry::enter();
    for width in [0, 1, 4, 1023, 1024, 1025, 2048] {
        for hit in [false, true] {
            for ordinary in [true, false] {
                let mut s = exact_session();
                let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
                let (value, log) = observe(None, None, || run(&mut s, &query(width, hit)));
                assert_eq!(
                    value,
                    system_expr(if hit || width == 0 { "True" } else { "False" })
                );
                assert_eq!(log.admissions, usize::from(!ordinary));
                assert_eq!(
                    log.polls,
                    [width + 3],
                    "width={width} hit={hit} ordinary={ordinary}"
                );
            }
        }
    }
}

#[test]
fn pattern_syntax_and_live_head_both_restrict_admission() {
    let _entry = NativeStackEntry::enter();
    for (source, expected) in [
        ("MatchQ[g[1,2],HoldPattern[g[1,2]]]", "True"),
        ("MatchQ[g[1,2],Verbatim[g[1,2]]]", "True"),
        ("MatchQ[g[1,2],g[x_,2]]", "True"),
        ("MatchQ[g[1,2],g[x_,2]/;True]", "True"),
        ("MatchQ[g[1,2],g[_?Function[True],2]]", "True"),
        ("MatchQ[g[1,2],g[_Integer,2]]", "True"),
        ("MatchQ[g[1,2],If[True,g,f][1,2]]", "True"),
        ("p:=g[1,2]; MatchQ[g[1,2],p]", "True"),
        ("k=2; MatchQ[g[1,2],g[1,k]]", "True"),
        ("MatchQ[g[1],g[1,2]]", "False"),
        ("MatchQ[f[1,2],g[1,2]]", "False"),
        ("g[5]:=8; MatchQ[g[1,2],g[1,2]]", "True"),
        ("g[x_]/;False:=8; MatchQ[g[1,2],g[1,2]]", "True"),
        ("g[0][x_]:=x; MatchQ[g[1,2],g[1,2]]", "True"),
        ("Block[{g=other},MatchQ[other[1,2],g[1,2]]]", "True"),
        ("g:=other; MatchQ[other[1,2],g[1,2]]", "True"),
        ("MatchQ[(g=other;other[1,2]),g[1,2]]", "True"),
    ] {
        let mut s = exact_session();
        let (value, log) = observe(None, None, || {
            s.eval_request(source)
                .unwrap_or_else(|e| panic!("{source}: {e:?}"))
                .value
        });
        assert_eq!(value, system_expr(expected), "{source}");
        assert_eq!(log.admissions, 0, "{source}");
        assert_eq!(log.raw.len(), 1, "{source}");
    }
}

#[test]
fn exact_operands_obey_live_normalization_and_pattern_syntax() {
    for (source, answer, exact) in [
        ("MatchQ[pair[1+1,1],pair[2,1]]", "True", true),
        ("MatchQ[pair[1+1,1],pair[1,2]]", "False", true),
        (
            "MatchQ[Other`HoldPattern[1],Other`HoldPattern[1]]",
            "True",
            true,
        ),
        ("MatchQ[pair[1,2],pair[1|3,2]]", "True", false),
        ("MatchQ[pair[1,2],pair[__Integer]]", "True", false),
        (
            "MatchQ[Hold[pair[1]],HoldPattern[Hold[pair[_]]]]",
            "True",
            false,
        ),
        (
            "MatchQ[Hold[Unevaluated[1]],Hold[Unevaluated[1]]]",
            "True",
            false,
        ),
        (
            "SetAttributes[pair,Orderless]; MatchQ[pair[2,1],pair[1,2]]",
            "True",
            false,
        ),
        (
            "SetAttributes[pair,Flat]; MatchQ[pair[1,pair[2]],pair[1,2]]",
            "True",
            false,
        ),
        (
            "SetAttributes[pair,OneIdentity]; MatchQ[1,pair[1]]",
            "True",
            false,
        ),
    ] {
        let mut s = exact_session();
        let (result, log) = observe(None, None, || s.eval_request(source).unwrap());
        assert_eq!(result.value, system_expr(answer), "{source}");
        assert_eq!(log.admissions, usize::from(exact), "{source}");
    }
}

#[test]
fn subject_can_suspend_then_install_a_suspending_pattern_definition() {
    let source = r#"Reap[MatchQ[(Sow[1]; InputString["value"];
        pat[1] := (Sow[3]; InputString["pattern"]; Sow[4]; pair[1]);
        Sow[2]; pair[1]),pat[1]]]"#;
    for observed in [false, true] {
        let mut s = exact_session();
        let _profile = observed.then(profiling::tests::engine_support::enabled);
        let (done, log) = observe(None, None, || {
            let first = s.eval_request(source).unwrap_err();
            assert!(
                matches!(first.error, SessionRequestError::InputRequired { request } if request.prompt == "value")
            );
            let second = s.resume_eval_request_with_input("v").unwrap_err();
            assert!(
                matches!(second.error, SessionRequestError::InputRequired { request } if request.prompt == "pattern")
            );
            s.resume_eval_request_with_input("p").unwrap()
        });
        assert_eq!(done.value, s.lower_text("{True,{{1,2,3,4}}}").unwrap());
        assert_eq!((log.raw.as_slice(), log.admissions), (&[false][..], 0));
        if observed {
            assert_eq!(log.scans, 0);
            Session::logical_profile_test_assert_quiescent();
        } else {
            assert_eq!(log.scans, 1, "the value revoked the raw syntax bit");
        }
    }
}

#[test]
fn orderless_installed_after_prepare_changes_the_match() {
    fn orderless(s: &mut Session) {
        s.set_attribute_set_for_symbol(
            Symbol::from_name("g"),
            AttributeSet::from_attribute(Attribute::Orderless),
        );
    }
    let _entry = NativeStackEntry::enter();
    for ordinary in [false, true] {
        let mut s = exact_session();
        let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
        let (value, log) = observe(Some(orderless), None, || {
            run(&mut s, "MatchQ[g[1,2],g[2,1]]")
        });
        assert_eq!(
            value,
            system_expr("True"),
            "attribute installed at MatchPrepared"
        );
        assert_eq!(log.raw, [!ordinary]);
        assert_eq!(log.admissions, 0);
    }
}

#[test]
fn a_deadline_trace_or_exported_debugger_skips_the_argument_scans() {
    let _entry = NativeStackEntry::enter();
    for mode in ["trace", "meter", "deadline", "debugger"] {
        let mut s = exact_session();
        match mode {
            "trace" => s.enable_tracing(true),
            "meter" => {
                s.current_memory_limit = Some(usize::MAX);
                s.note_accounting_arm();
            }
            "deadline" => s.current_time_deadline = Some(Instant::now() + Duration::from_secs(60)),
            _ => drop(s.vm_pause_handle().unwrap()),
        }
        let (value, log) = observe(None, None, || run(&mut s, &query(800, true)));
        assert_eq!(value, system_expr("True"));
        assert_eq!(log.raw, [false], "{mode}");
        assert_eq!((log.scans, log.admissions), (0, 0), "{mode}");
    }
}

#[test]
fn interrupts_at_issue_and_each_part_of_the_match_preserve_retirement() {
    let width = 800;
    for hit in [false, true] {
        for turn in [0, 1, 2, width / 2 + 1, width + 2, width + 3] {
            let mut ordinary = None;
            for debug in [true, false] {
                let mut s = exact_session();
                s.eval_request("journal=0").unwrap();
                let _cancel = s.request_cancel_handle();
                let _debugger = debug.then(|| s.vm_pause_handle().unwrap());
                let source = format!(
                    "WithCleanup[WithCleanup[{}, journal=10*journal+1],journal=10*journal+2]",
                    query(width, hit)
                );
                let (result, log) = observe(None, Some(turn), || s.eval_request(&source).unwrap());
                assert_eq!(
                    result.termination,
                    Some(EvalTerminationReason::Cancelled),
                    "{turn} {debug}"
                );
                assert_eq!(log.polls, [turn.max(1)]);
                assert_eq!(log.admissions, usize::from(!debug));
                let next = s.eval_request("{journal,1+1}").unwrap();
                assert_eq!(next.value, s.lower_text("{0,2}").unwrap());
                let seen = (result, next);
                if let Some(reference) = &ordinary {
                    assert_eq!(&seen, reference, "turn {turn}, hit {hit}");
                } else {
                    ordinary = Some(seen);
                }
            }
        }
    }
}

#[test]
fn cancellation_at_the_following_input_retires_the_inner_cleanup_first() {
    for ordinary in [false, true] {
        let mut s = exact_session();
        let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
        s.eval_request("journal=0").unwrap();
        let handle = s.request_cancel_handle();
        let source = format!(
            r#"WithCleanup[WithCleanup[({};InputString["next"]),journal=10*journal+1],journal=10*journal+2]"#,
            query(4, true)
        );
        let (wait, log) = observe(None, None, || s.eval_request(&source).unwrap_err());
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("next")
            }
        );
        assert_eq!(log.admissions, usize::from(!ordinary));
        handle.cancel();
        let done = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(
            done.messages
                .iter()
                .map(|m| (m.symbol.as_str(), m.tag.as_str()))
                .collect::<Vec<_>>(),
            [("General", "cancel")]
        );
        assert!(done.prints.is_empty());
        assert_eq!(
            s.eval_request("journal").unwrap().value,
            Expr::small_integer(12)
        );
    }
}

#[test]
fn an_interrupt_beyond_the_boolean_is_never_spent_inside_the_match() {
    for n in [1023, 1025] {
        for ordinary in [false, true] {
            let mut s = exact_session();
            let _cancel = s.request_cancel_handle();
            let _handle = ordinary.then(|| s.vm_pause_handle().unwrap());
            let (result, _) = observe(None, Some(n + 4), || {
                s.eval_request(&query(n, false)).unwrap()
            });
            assert_eq!(result.termination, None, "extra checked turn at width {n}");
            assert_eq!(result.value, system_expr("False"));
        }
    }
}

#[test]
fn a_live_deadline_and_pause_preserve_interrupt_precedence() {
    fn arm(s: &mut Session) {
        s.vm_pause_handle().unwrap().request_pause();
        s.eval_deadline = Some(Instant::now());
    }
    for cancel in [false, true] {
        for ordinary in [false, true] {
            let mut s = exact_session();
            let _handle = ordinary.then(|| s.vm_pause_handle().unwrap());
            let _cancel = s.request_cancel_handle();
            let (result, log) = observe(Some(arm), cancel.then_some(0), || {
                s.eval_request(&query(4, true)).unwrap()
            });
            assert_eq!(log.admissions, 0);
            assert_eq!(
                result.termination,
                Some(if cancel {
                    EvalTerminationReason::Cancelled
                } else {
                    EvalTerminationReason::TimeConstraint
                })
            );
            assert_eq!(
                s.eval_request("17").unwrap_err().error,
                SessionRequestError::Paused
            );
            assert_eq!(
                s.resume_paused_vm_request(false).unwrap().value,
                Expr::small_integer(17)
            );
        }
    }
}

#[test]
fn a_prepared_limit_change_rechecks_depth_before_returning() {
    for ordinary in [false, true] {
        let mut s = exact_session();
        let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
        // The caller alone fits, the still-live reconstruction leaf does not.
        let (done, log) = observe(Some(|s| s.set_recursion_limit(1)), None, || {
            s.eval_request("MatchQ[pair[2,1],pair[1,2]]").unwrap()
        });
        assert_eq!(log.admissions, usize::from(!ordinary));
        assert_eq!(
            done.termination,
            Some(EvalTerminationReason::RecursionLimit)
        );
    }
}

#[test]
fn stack_limit_at_prepared_issue_survives_a_smaller_resume_stack() {
    for ordinary in [false, true] {
        for tight in [false, true] {
            let mut s = exact_session();
            let _handle = ordinary.then(|| s.vm_pause_handle().unwrap());
            let source = format!(
                r#"WithCleanup[Block[{{x=1}},(InputString["go"];{})],Null]"#,
                query(800, true)
            );
            assert!(matches!(
                s.eval_request(&source).unwrap_err().error,
                SessionRequestError::InputRequired { .. }
            ));
            std::thread::Builder::new()
                .stack_size(2 << 20)
                .spawn(move || {
                    let arm: Option<fn(&mut Session)> =
                        tight.then_some(|s| s.set_native_stack_limit(1));
                    let (result, log) = observe(arm, None, || {
                        s.resume_eval_request_with_input("go").unwrap()
                    });
                    assert_eq!(log.admissions, usize::from(!ordinary));
                    assert_eq!(
                        result.termination,
                        tight.then_some(EvalTerminationReason::StackLimit)
                    );
                    if !tight {
                        assert_eq!(result.value, system_expr("True"));
                    }
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }
}
