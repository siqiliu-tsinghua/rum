use super::*;
use crate::runtime::{EvalTerminationReason, SessionRequestError};

#[test]
fn parked_guard_uses_its_snapshot_then_reads_the_new_ordered_guards() {
    let _entry = NativeStackEntry::enter();
    for compact in [false, true] {
        let mut s = session(compact);
        s.eval_request(r#"n=0; g:=123/;(n=n+1;InputString["old"]==="yes")"#)
            .unwrap();
        let mut prompts = Vec::new();
        let mut result = s.eval_request("{g,g,g,n}");
        for (i, expected) in ["old", "old", "new"].into_iter().enumerate() {
            let err = result.unwrap_err();
            let SessionRequestError::InputRequired { request } = err.error else {
                panic!("expected {expected}, got {:?}", err.error)
            };
            prompts.push(request.prompt.clone());
            assert_eq!(request.prompt, expected, "guard effect sequence");
            if i == 1 {
                // An already accepted request owns the old guard frontier and body.
                let body=s.lower_text(r#"Condition[77,Condition[(n=n+10; InputString["new"]==="yes"),(n=n+100;True)]]"#).unwrap();
                s.eval_set_delayed(&[Expr::Atom(Atom::Symbol(g())), body])
                    .unwrap();
            }
            result = s.resume_eval_request_with_input("yes");
        }
        assert_eq!(
            result.unwrap().value,
            s.lower_text("{123,123,77,112}").unwrap()
        );
        println!(
            "{} guard prompts={prompts:?} values=[123,123,77] count=112",
            if compact { "compact" } else { "traced" }
        );
    }
}

#[test]
fn ordered_decline_reads_the_dynamic_binding_at_decline_inside_block_and_module() {
    for compact in [false, true] {
        for scope in ["Block", "Module"] {
            let mut s = session(compact);
            s.eval_request(r#"n=0; b=81; g:=Condition[123,Condition[(n=10*n+1;True),(n=10*n+2;InputString["decline"];False)]]"#).unwrap();
            let initial = s.push_dynamic_own_value_binding(g(), Some(Expr::small_integer(17)));
            let source = format!("{scope}[{{b=7}},{{g,b,n}}]");
            let pending = s.eval_request(&source).unwrap_err();
            assert!(
                matches!(pending.error,SessionRequestError::InputRequired{request} if request.prompt=="decline")
            );
            let later = s.push_dynamic_own_value_binding(g(), Some(Expr::small_integer(41)));
            let (compact_hits, outcome) = watch(
                |hits: &mut usize, m, _| {
                    *hits += usize::from(matches!(m.frames.last(), Some(Frame::GuardedScalar(_))));
                    Ok(())
                },
                || s.resume_eval_request_with_input("reply"),
            );
            assert_eq!(compact_hits, 0);
            assert_eq!(outcome.unwrap().value, s.lower_text("{41,7,12}").unwrap());
            s.truncate_dynamic_own_value_bindings(later);
            s.truncate_dynamic_own_value_bindings(initial);
            assert_eq!(s.eval_request("b").unwrap().value, Expr::small_integer(81));
            println!(
                "{} {scope} guard order=12 dynamic=41 restored=81",
                if compact { "compact" } else { "traced" }
            );
        }
    }
}

#[test]
fn stepping_or_cancelling_a_compact_push_preserves_cleanup_and_the_next_read() {
    for cancel in [false, true] {
        let mut s = session(true);
        s.eval_request("g:=123/;True; log=0").unwrap();
        let (hits, stopped) = watch(
            |hits: &mut usize, m, s| {
                if position(m, g()).is_some_and(|(p, compact)| compact && p.stage() == 0) {
                    *hits += 1;
                    s.vm_pause_handle().unwrap().request_pause();
                }
                Ok(())
            },
            || s.eval_request("WithCleanup[WithCleanup[{g,g},log=10*log+1],log=10*log+2]"),
        );
        assert_eq!(hits, 1, "debugger interrupted a real compact entry");
        assert_eq!(stopped.unwrap_err().error, SessionRequestError::Paused);
        if cancel {
            s.request_cancel_handle().cancel();
            let done = s
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        } else {
            let (positions, step) = watch(
                |seen: &mut Vec<usize>, m, _| {
                    if let Some((p, compact)) = position(m, g()) {
                        assert!(!compact, "parked scalar was not materialized");
                        seen.push(p.stage());
                    }
                    Ok(())
                },
                || s.resume_paused_vm_request(true),
            );
            assert_eq!(
                positions,
                [0, 1, 2],
                "one guest instruction includes both non-pausing boundaries"
            );
            assert_eq!(step.unwrap_err().error, SessionRequestError::Paused);
            assert_eq!(
                s.resume_paused_vm_request(false).unwrap().value,
                s.lower_text("{123,123}").unwrap()
            );
        }
        assert!(!s.vm_paused());
        assert!(s.pending_input_request().is_none());
        assert_eq!(
            s.eval_request("{log,g}").unwrap().value,
            s.lower_text("{12,123}").unwrap()
        );
    }
}

#[test]
fn delayed_return_cycle_and_input_keep_the_ordinary_rhs() {
    for compact in [false, true] {
        let mut s = session(compact);
        let (compact, ()) = watch(
            |hits: &mut usize, m, _| {
                *hits += usize::from(matches!(m.frames.last(), Some(Frame::GuardedScalar(_))));
                Ok(())
            },
            || {
                s.eval_request("g:=Return[19]/;True").unwrap();
                assert_eq!(
                    s.eval_request("{g,g}").unwrap().value,
                    s.lower_text("{19,19}").unwrap()
                );
                s.eval_request("g:=(g;8)/;True").unwrap();
                let cycle = s.eval_request("g").unwrap();
                assert_eq!(
                    cycle.termination,
                    Some(EvalTerminationReason::IterationLimit)
                );
                assert!(
                    cycle
                        .messages
                        .iter()
                        .any(|msg| msg.tag == "passlim" && msg.text.contains("cycle"))
                );
                s.eval_request(r#"g:=(InputString["body"];27)/;True"#)
                    .unwrap();
                let err = s.eval_request("g").unwrap_err();
                assert!(
                    matches!(err.error,SessionRequestError::InputRequired{request} if request.prompt=="body")
                );
                assert_eq!(
                    s.resume_eval_request_with_input("reply").unwrap().value,
                    Expr::small_integer(27)
                );
            },
        );
        assert_eq!(compact, 0);
    }
}

#[test]
fn longer_guard_lists_and_other_literal_types_keep_the_ordinary_constructor() {
    for (rhs, expected) in [
        ("Condition[123,Condition[True,True]]", "123"),
        (r#""word"/;True"#, r#""word""#),
        ("18446744073709551616/;True", "18446744073709551616"),
    ] {
        let mut s = session(true);
        s.eval_request(&format!("g:={rhs}")).unwrap();
        let (guards, outcome) = watch(
            |guards: &mut usize, m, _| {
                if let Some(Frame::Scope(f)) = m.frames.last() {
                    match &f.phase {
                        ScopePhase::OwnGuard(..) => *guards += 1,
                        ScopePhase::ScalarGuard(..) => panic!("fallback used the inline singleton"),
                        _ => (),
                    }
                }
                assert!(!matches!(m.frames.last(), Some(Frame::GuardedScalar(_))));
                Ok(())
            },
            || s.eval_request("{g,g}"),
        );
        assert_eq!(guards, if rhs.starts_with("Condition") { 4 } else { 2 });
        assert_eq!(
            outcome.unwrap().value,
            s.lower_text(&format!("{{{expected},{expected}}}")).unwrap()
        );
    }
}

#[test]
fn live_definition_after_the_guard_decides_whether_the_scalar_needs_a_return_boundary() {
    for delayed in [false, true] {
        let mut s = session(true);
        s.eval_request("g:=123/;True").unwrap();
        let mut deliveries = 0;
        let (entries, value) = watch(
            move |entries: &mut Vec<(bool, bool)>, m, s| {
                if matches!(m.frames.last(), Some(Frame::Scope(f)) if matches!(f.phase, ScopePhase::ScalarGuard(..)))
                {
                    deliveries += 1;
                    if deliveries == 2 {
                        if delayed {
                            s.eval_set_delayed(&[
                                Expr::Atom(Atom::Symbol(g())),
                                Expr::small_integer(91),
                            ])?;
                        } else {
                            s.store_immediate_symbol_own_value(g(), Expr::small_integer(91));
                        }
                    }
                }
                if let Some((p, compact)) = position(m, g()) {
                    if p.stage() == 0 {
                        entries.push((compact, p.catch_return));
                    }
                }
                Ok(())
            },
            || s.eval_request("{g,g,g}"),
        );
        assert_eq!(value.unwrap().value, s.lower_text("{123,123,91}").unwrap());
        if delayed {
            assert_eq!(entries, [(false, true), (true, true), (false, true)]);
        } else {
            assert_eq!(entries, [(false, true)]);
        }
    }
}
