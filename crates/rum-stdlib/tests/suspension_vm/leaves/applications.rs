//! Two real waits, queued and stepped execution, cancellation at the second
//! wait, and complete response/trace comparisons via the leaf harness.
use super::*;
use rum_runtime::kernel_api::{BuiltinSpec, HoldAttribute, MemoryGrowthContract};

#[test]
fn computed_head_precedes_the_operand_that_rebinds_it() {
    let source = r#"choice=Function[{x,y},HoldComplete[x,y],HoldFirst];
        {(InputString["first"];choice)[InputString["never"],
            (choice=9; InputString["second"])],choice}"#;
    let expected = session()
        .lower_text(r#"{HoldComplete[InputString["never"],"8"],9}"#)
        .unwrap();
    two_reads(source, expected);
}

#[test]
fn lexical_capture_survives_held_sequence_and_active_escape() {
    let source = r#"Function[p,Function[{x,y,z},HoldComplete[p,x,y,z],HoldAll]][InputString["first"]][
        Sequence[InputString["never"],2],Evaluate[InputString["second"]]]"#;
    let expected = session()
        .lower_text(r#"HoldComplete["12",InputString["never"],2,"8"]"#)
        .unwrap();
    two_reads(source, expected);
}

#[test]
fn evaluate_in_a_function_constructor_runs_before_application() {
    two_reads(
        r#"Function[x,Evaluate[InputString["first"]],HoldRest][InputString["second"]]"#,
        text("12"),
    );
}

#[test]
fn callable_attributes_apply_to_the_resolved_function() {
    let s = session();
    for (source, expected) in [
        (
            "Function[{x,y},HoldComplete[x,y],{Orderless,Protected}][2,1]",
            "HoldComplete[1,2]",
        ),
        (
            "Function[x,HoldComplete[x],SequenceHold][Sequence[1,2]]",
            "HoldComplete[Sequence[1,2]]",
        ),
        (
            "Function[x,HoldComplete[x],HoldAllComplete][Evaluate[InputString[]]]",
            "HoldComplete[Evaluate[InputString[]]]",
        ),
        (
            "Function[{x,y},HoldComplete[x,y],{HoldAll,Flat}][Function[{x,y},HoldComplete[x,y],{HoldAll,Flat}][a,b]]",
            "HoldComplete[a,b]",
        ),
        ("Function[x,x+1,Listable][{1,2}]", "{2,3}"),
        ("Map[Function[x,x+1,Listable],{{1,2}}]", "{{2,3}}"),
        (
            "TagSetDelayed[t, Function[x,8,HoldAllComplete][t],7]; Function[x,8,HoldAllComplete][t]",
            "8",
        ),
        (
            "TagSetDelayed[t, Function[x,8,HoldAll][t],7]; Function[x,8,HoldAll][t]",
            "7",
        ),
    ] {
        compare(source, &[], s.lower_text(expected).unwrap());
    }
}

#[test]
fn a_resolved_stage_has_only_its_original_callers_completion() {
    two_reads(
        r#"(InputString["first"]; Power)[If[InputString["second"]==="8",2,0],3]"#,
        int(8),
    );
    two_reads(
        r#"(InputString["first"]; If)[True,InputString["second"],InputString["never"]]"#,
        text("8"),
    );
    two_reads(
        r#"f := (InputString["first"]; Function[{x,y},HoldComplete[x,y],HoldAll]); f[Unevaluated[Print[1]],Evaluate[InputString["second"]]]"#,
        session()
            .lower_text(r#"HoldComplete[Print[1],"8"]"#)
            .unwrap(),
    );
}

#[test]
fn suspended_upvalue_guards_precede_the_handler_and_the_callable_body() {
    for call in ["Plus[t,3]", "Power[t,3]", "Function[x,8,HoldAll][t]"] {
        let source = format!(
            r#"TagSetDelayed[t, {call} /; InputString["first"]==="12", InputString["second"]]; {call}"#
        );
        two_reads(&source, text("8"));
    }
}

#[test]
fn a_rule_returning_a_function_uses_its_instantiated_binders() {
    // The argument y must not be captured by the inner formal named y.
    two_reads_with_cancel(
        r#"mk[x_]:=Function[{y,z},HoldComplete[x,y,z],HoldRest];
           mk[y][InputString["first"],Evaluate[InputString["second"]]]"#,
        session().lower_text(r#"HoldComplete[y,"12","8"]"#).unwrap(),
        |first, second, done| {
            // Exact identities must persist across both wakes within a
            // session. Only then align the two sessions' fresh counters.
            assert!(second.starts_with(first));
            assert!(done.starts_with(second));
            align_trace(first);
            align_trace(second);
            align_trace(done);
        },
    );
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.eval_request("mk[x_]:=Function[q,HoldComplete[q],HoldFirst]")
            .unwrap();
        let make = |s: &mut Session| {
            let answer = s.eval_request("mk[1]").unwrap();
            let result = answer.trace.iter().find_map(|event| match event {
                TraceEvent::RuleApplied { result, .. } => Some(result),
                _ => None,
            });
            assert_eq!(result, Some(&answer.value));
            answer.value
        };
        assert_ne!(make(&mut s), make(&mut s));
    }
}

#[test]
fn nested_data_checks_the_resolved_base_and_runs_the_selected_guard() {
    two_reads(
        r#"h[0][x_] /; InputString["second"]==="8" := {x,7}; h[0][InputString["first"]]"#,
        list(vec![text("12"), int(7)]),
    );
    two_reads(
        r#"h[0] := (InputString["first"];Function[{x,y},y,HoldFirst]);
            h[0][InputString["never"],InputString["second"]]"#,
        text("8"),
    );
}

#[test]
fn unrelated_tags_do_not_mask_live_primitive_and_list_tags() {
    for (prefix, expected) in [
        ("", 2),
        (
            "Unprotect[List]; TagSetDelayed[List,Length[List[1,2]],71];",
            71,
        ),
    ] {
        let source = format!(
            "TagSetDelayed[t, Identity[t], 7]; {prefix} {{Less[3,2],Identity[3],Identity[t],Length[{{1,2}}]}}"
        );
        compare(
            &source,
            &[],
            list(vec![
                Expr::system_symbol("False"),
                int(3),
                int(7),
                int(expected),
            ]),
        );
    }
}

#[test]
fn head_operand_and_body_publish_their_own_effects_exactly_once() {
    let source = r#"hits=0; out=(Print["head"];InputString["first"];Function[x,(Print[x];Power[1];hits=hits+1;x),HoldRest])[(Print["arg"];InputString["second"])]"#;
    let replies = [("first", "12"), ("second", "8")];
    let (direct, pauses) = run(source, &replies, false, false);
    assert_eq!(pauses[0].prints, ["head"]);
    assert_eq!(pauses[1].prints, ["head", "arg"]);
    assert!(pauses.iter().all(|p| p.messages.is_empty()));
    assert_eq!(direct.prints, ["head", "arg", "8"]);
    assert_eq!(direct.messages.len(), 1);
    assert_eq!(direct.messages[0].symbol, "Power");
    assert_eq!(direct.messages[0].tag, "argx");
    assert_eq!(direct.value, text("8"));
    for breakpoint in [false, true] {
        assert_eq!(run(source, &replies, breakpoint, true).0, direct);
        let (done, waits) = run(source, &replies, breakpoint, false);
        assert_eq!(waits, pauses);
        assert_eq!(done, direct);
        let mut s = delivery(breakpoint);
        s.eval_request(source).unwrap_err();
        s.resume_eval_request_with_input("12").unwrap_err();
        s.request_cancel_handle().cancel();
        let cancelled = s.resume_eval_request_with_input("8").unwrap();
        assert_eq!(
            cancelled.termination,
            Some(rum_runtime::EvalTerminationReason::Cancelled)
        );
        assert_eq!(cancelled.prints, ["head", "arg"]);
        assert_eq!(cancelled.messages.len(), 1);
        assert_eq!(cancelled.messages[0].symbol, "General");
        assert_eq!(cancelled.messages[0].tag, "cancel");
        assert!(s.pending_input_request().is_none());
        assert_eq!(
            s.eval_request("{hits,out}").unwrap().value,
            list(vec![int(0), Expr::symbol("out")])
        );
    }
    let mut s = session();
    for (_, reply) in replies {
        s.queue_input_response(reply);
    }
    s.vm_pause_handle().unwrap().request_pause();
    let mut result = s.eval_request(source);
    let mut steps = 0;
    while matches!(&result, Err(wait) if wait.error==SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 500);
        result = s.resume_paused_vm_request(true);
    }
    assert!(steps > 1);
    assert_eq!(result.unwrap(), direct);
    assert_eq!(
        s.eval_request("{hits,out}").unwrap().value,
        list(vec![int(1), text("8")])
    );
}

#[test]
fn an_earlier_hold_changes_primitive_preparation_before_the_first_operand() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let source = r#"Power[InputString["never"],2]"#;
        let expected = s.lower_text(source).unwrap();
        let first = s
            .eval_request(&format!(
                "Unprotect[Power];SetAttributes[Power,HoldFirst];{source}"
            ))
            .unwrap();
        assert!(first.messages.is_empty(), "{first:?}");
        assert_eq!(first.value, expected);
        assert_eq!(s.eval_request(source).unwrap().value, expected);
        assert!(s.pending_input_request().is_none());
        // Changing only write protection does not invalidate the operand ABI.
        s.enable_tracing(false);
        let done = s
            .eval_request("Unprotect[Print];Unprotect[Function];Function[x,Print[x]][7]")
            .unwrap();
        assert!(done.messages.is_empty());
        assert_eq!(done.prints, ["7"]);
    }
}

#[test]
fn compact_calls_use_the_abi_at_entry_even_without_tracing() {
    for source in [
        "Unprotect[Print]; SetAttributes[Print,Orderless]; Print[2,1]",
        "Unprotect[Function]; SetAttributes[Function,SequenceHold]; Function[x,x][2]",
    ] {
        for trace in [false, true] {
            let [reference, vm] = [false, true].map(|breakpoint| {
                let mut s = delivery(breakpoint);
                s.enable_tracing(trace);
                s.eval_request(source).unwrap()
            });
            assert!(reference.messages.is_empty());
            if source.starts_with("Unprotect[Print]") {
                assert_eq!(reference.prints, ["12"]);
            } else {
                assert_eq!(reference.value, int(2));
            }
            assert_eq!(reference, vm, "{source}");
        }
    }
}

#[test]
fn a_unary_splice_precedes_user_head_normalization() {
    two_reads(
        r#"SetAttributes[f,Orderless]; f[Sequence[InputString["first"],InputString["second"]]]"#,
        session().lower_text(r#"f["12","8"]"#).unwrap(),
    );
    compare(
        "SetAttributes[f,Orderless]; f[Sequence[2,1]]",
        &[],
        session().lower_text("f[1,2]").unwrap(),
    );
}

#[test]
fn a_compact_reheaded_call_finishes_before_the_outer_operands() {
    let source = r#"p=Power; p[1][InputString["first"],InputString["second"]]"#;
    let plan = [("first", "12"), ("second", "8")];
    let (direct, waits) = run(source, &plan, false, false);
    assert_eq!(waits[0].messages.len(), 2);
    assert_eq!(waits[1].messages, waits[0].messages);
    // The enclosing application and CompoundExpression each revisit once.
    assert_eq!(direct.messages.len(), 4);
    assert!(
        direct
            .messages
            .iter()
            .all(|m| m.symbol == "Power" && m.tag == "argx")
    );
    assert_eq!(
        direct.value,
        session().lower_text(r#"Power[1]["12","8"]"#).unwrap()
    );
    for breakpoint in [false, true] {
        assert_eq!(run(source, &plan, breakpoint, true).0, direct);
        let (done, pauses) = run(source, &plan, breakpoint, false);
        assert_eq!(pauses, waits);
        assert_eq!(done, direct);
    }
}

#[test]
fn a_mapped_function_checks_its_constructor_before_the_source() {
    two_reads(
        r#"Unprotect[Function]; SetAttributes[Function,SequenceHold];
            Map[Function[x,x],{InputString["first"],InputString["second"]}]"#,
        list(vec![text("12"), text("8")]),
    );
    let mut s = session();
    s.eval_request("Unprotect[Function]; SetAttributes[Function,SequenceHold]")
        .unwrap();
    assert_eq!(
        s.eval_request("Map[Function[x,x],{1,2}]").unwrap().value,
        list(vec![int(1), int(2)])
    );
}

#[test]
fn changing_the_callback_plan_in_the_collection_cannot_restart_map() {
    let mut s = session();
    let err = s
        .eval_request(
            r#"Unprotect[Function];n=0;
        Map[Function[x,x],{n=n+1,SetAttributes[Function,SequenceHold],InputString["never"]}]"#,
        )
        .unwrap_err();
    assert!(
        matches!(&err.error, SessionRequestError::Other {message} if message.contains("stale VM argument preparation for Function")),
        "{err:?}"
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.eval_request("n").unwrap().value, int(1));
}

#[test]
fn a_mapped_argument_rechecks_bindings_from_an_earlier_element() {
    two_reads(
        r#"Map[Function[x,If[x===1,y=InputString["first"],{x,InputString["second"]}]],{1,y}]"#,
        list(vec![text("12"), list(vec![text("12"), text("8")])]),
    );
}

#[test]
fn an_escaped_map_operand_is_prepared_by_the_function() {
    for source in [
        r#"Map[Function[x,f[x]], {Unevaluated[InputString["first"]],Unevaluated[InputString["second"]]}]"#,
        r#"items={Unevaluated[InputString["first"]],Unevaluated[InputString["second"]]}; Map[Function[x,f[x]],items]"#,
    ] {
        two_reads(source, session().lower_text(r#"{f["12"],f["8"]}"#).unwrap());
    }
    two_reads(
        r#"Map[Function[x,HoldComplete[x]], Unevaluated[{InputString["first"],InputString["second"]}]]"#,
        session()
            .lower_text(r#"{HoldComplete["12"],HoldComplete["8"]}"#)
            .unwrap(),
    );
}

#[test]
fn a_mapped_function_checks_tags_before_the_body() {
    two_reads(
        r#"TagSetDelayed[t,Function[x,7][t] /; InputString["first"]==="12", InputString["second"]];
           Map[Function[x,7],{1,t,3}]"#,
        list(vec![int(7), text("8"), int(7)]),
    );
}

#[test]
fn a_returned_function_constructor_uses_the_fresh_registration() {
    let mut s = session();
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "Function",
        "replacement",
        HoldAttribute::HoldAll,
        |_, _, _| Ok(int(41)),
        MemoryGrowthContract::NonAmplifying,
    ));
    for source in ["Function[1]", "Extract[{1,2},{1},Function]"] {
        assert_eq!(s.eval_request(source).unwrap().value, int(41), "{source}");
    }
}

#[test]
fn the_literal_constructor_cannot_hide_a_released_hold() {
    let mut s = session();
    let first = s
        .eval_request(
            r#"Unprotect[Function]; ClearAttributes[Function,HoldAll];
        Function[x,InputString["body"]][InputString["operand"]]"#,
        )
        .unwrap_err();
    assert_eq!(
        first.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("body")
        }
    );
    let second = s.resume_eval_request_with_input("a").unwrap_err();
    assert_eq!(
        second.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("operand")
        }
    );
    let done = s.resume_eval_request_with_input("b").unwrap();
    assert_eq!(done.value, text("a"));
    assert!(done.messages.is_empty() && s.pending_input_request().is_none());
    // The constructor runs once before Map can expose its source.
    let wait = s
        .eval_request(r#"Map[Function[x,InputString["once"]],{1,2}]"#)
        .unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("once")
        }
    );
    assert_eq!(
        s.resume_eval_request_with_input("one").unwrap().value,
        list(vec![text("one"), text("one")])
    );
}

#[test]
fn threaded_power_issues_the_produced_elements_in_order() {
    // No input may occur in the outer argument preparation: the raw list
    // must first reach threading, then each produced Power consumes a read.
    two_reads(
        r#"{0,Power[Unevaluated[{If[InputString["first"]==="12",2,0],If[InputString["second"]==="8",3,0]}],3],9}"#,
        list(vec![int(0), list(vec![int(8), int(27)]), int(9)]),
    );
    residual(&mut session(), "Power[{2,3},{1}]", "Thread", "tdlen");
}

#[test]
fn comparison_retains_its_completed_operand_and_caller() {
    two_reads(
        r#"hits=0; {Less[(hits=hits+1;If[InputString["first"]==="12",2^3,10]),(hits=hits+2;If[InputString["second"]==="8",9,0])],hits}"#,
        list(vec![Expr::system_symbol("True"), int(3)]),
    );
}

#[test]
fn compact_returns_and_reheaded_scalar_calls_pay_the_same_pass_budget() {
    for breakpoint in [false, true] {
        for tracing in [false, true] {
            for (limit, source) in [
                (0, "1"),
                (1, "x"),
                (1, "If[True,1,2]"),
                (1, "Print[1];Print[2]"),
                (2, "f[(f=Function[x,0];3)]"),
            ] {
                let mut s = delivery(breakpoint);
                s.eval_request("x=3").unwrap();
                s.enable_tracing(tracing);
                s.set_evaluation_pass_limit(limit);
                let outcome = if breakpoint && limit == 0 {
                    // The entry budget is exhausted before the first instruction.
                    // A pending debugger stop cannot preempt that refusal.
                    s.vm_pause_handle().unwrap().request_pause();
                    let done = s.inner.eval_request(source).unwrap();
                    assert!(!s.vm_paused());
                    assert!(done.trace.is_empty() && done.prints.is_empty());
                    done
                } else {
                    s.eval_request(source).unwrap()
                };
                assert_eq!(
                    outcome.termination,
                    Some(rum_runtime::EvalTerminationReason::IterationLimit)
                );
                assert_eq!(
                    outcome.value.to_string(),
                    r#"TerminatedEvaluation["IterationLimit"]"#,
                    "{source}"
                );
                assert_eq!(outcome.messages.len(), 1);
                assert_eq!(outcome.messages[0].tag, "passlim");
                if source.starts_with("Print") {
                    assert_eq!(outcome.prints, ["1"]);
                }
                assert!(s.pending_input_request().is_none());
                s.set_evaluation_pass_limit(3);
                assert_eq!(
                    s.eval_request("g[(g=Function[x,0];3)]").unwrap().value,
                    int(0)
                );
            }
        }
    }
}

#[test]
fn replacement_during_a_wait_revokes_the_plan_not_the_fresh_override() {
    for (name, expression, fresh) in [
        (
            "Power",
            r#"Power[InputString["park"],InputString["never"]]"#,
            r#"Power[InputString["never"],2]"#,
        ),
        (
            "Less",
            r#"Less[InputString["park"],InputString["never"]]"#,
            r#"Less[InputString["never"],2]"#,
        ),
        (
            "Function",
            r#"Function[{x,y},x,HoldRest][InputString["park"],InputString["never"]]"#,
            r#"Function[InputString["never"]]"#,
        ),
        (
            "Function",
            r#"Map[Function[x,x],{InputString["park"],InputString["never"]}]"#,
            r#"Function[InputString["never"]]"#,
        ),
        (
            "Function",
            r#"Map[Function[x,x,HoldFirst],{InputString["park"],InputString["never"]}]"#,
            r#"Function[InputString["never"]]"#,
        ),
        (
            "Derivative",
            r#"Derivative[1][InputString["park"],InputString["never"]]"#,
            r#"Derivative[InputString["never"]]"#,
        ),
    ] {
        let mut s = session();
        let first = s.eval_request(&format!("out={expression}")).unwrap_err();
        assert_eq!(
            first.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("park")
            }
        );
        s.register_builtin(BuiltinSpec::ordinary_with_hold(
            name,
            "hold override",
            HoldAttribute::HoldAll,
            |_, _, _| Ok(int(41)),
            MemoryGrowthContract::NonAmplifying,
        ));
        let stale = s.resume_eval_request_with_input("x").unwrap_err();
        assert!(
            matches!(stale.error, SessionRequestError::Other {ref message} if message.contains(&format!("stale VM binding for {name}"))),
            "{name}: {stale:?}"
        );
        assert!(s.pending_input_request().is_none());
        assert_eq!(s.eval_request("out").unwrap().value, Expr::symbol("out"));
        assert_eq!(s.eval_request(fresh).unwrap().value, int(41));
        assert!(s.pending_input_request().is_none());
    }
}
