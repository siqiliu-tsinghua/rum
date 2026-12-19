use super::*;

// The historical synchronous inlet census, plus the transferred cursors,
// loop/scope drivers, matching and rewriting. An invalid arity must retire
// locally, preserving the precise diagnostic and the next queued reply.
#[test]
fn invalid_calls_keep_their_residuals_tags_and_queue() {
    let mut s = session();
    s.enable_tracing(false);
    s.queue_input_response("sentinel");
    for (tag, heads) in [
        (
            "argtu",
            "AlignColumns Comap ComapApply Depth DumpSave Level MapAll MapIndexed MapThread Operate ParseArgs StringContainsQ StringCount StringDelete StringEndsQ StringFreeQ StringIndent StringMatchQ StringPosition StringSplit StringStartsQ StringWrap TemplateApply Through UrlDecode UrlEncode UrlParse Scan ReplaceList ReplaceAt ReplacePart For While Until Fold",
        ),
        (
            "argx",
            "HtmlUnescape Mean Median MatchQ ReplaceRepeated ReplaceAll ReplaceAllUnheld Table Do Sum Product Module Block",
        ),
        ("argt", "KeyMap KeyValueMap Values"),
        ("argm", "Part"),
        ("argb", "DeleteMissing"),
        ("argform", "Names"),
        ("", "EchoFunction Total"),
    ] {
        for head in heads.split_whitespace() {
            let args = if matches!(head, "Names" | "EchoFunction") {
                "1,2,3"
            } else {
                ""
            };
            let source = format!("{head}[{args}]");
            let result = s
                .eval_request(&source)
                .unwrap_or_else(|e| panic!("{source}: {e:?}"));
            assert_eq!(result.value, s.lower_text(&source).unwrap(), "{source}");
            if tag.is_empty() {
                assert!(result.messages.is_empty(), "{source}");
            } else {
                assert!(
                    matches!(result.messages.as_slice(), [m] if m.symbol == head && m.tag == tag),
                    "{source} {:?}",
                    result.messages
                );
            }
            assert!(s.pending_input_request().is_none());
        }
    }
    assert_eq!(
        s.eval_request("InputString[]").unwrap().value,
        text("sentinel")
    );
}

#[test]
fn input_arguments_and_parsed_reply_suspend_independently() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let mut result = s.eval_request(r#"hits=0; {InputString[Sequence[(hits=hits+1; InputString["prompt"]), FieldMasked -> (InputString["mask"];True)]], Input["expression"],hits}"#);
        for (prompt, password, reply) in [
            ("prompt", false, "prepared"),
            ("mask", false, ""),
            ("prepared", true, "answer"),
            ("expression", false, r#"InputString["inside"]"#),
            ("inside", false, "parsed"),
        ] {
            let error = result.unwrap_err().error;
            assert!(
                matches!(&error, SessionRequestError::InputRequired { request }
                if request.prompt == prompt && request.password == password),
                "{error:?}"
            );
            result = s.resume_eval_request_with_input(reply);
        }
        let response = result.unwrap();
        assert_eq!(
            response.value,
            list(vec![text("answer"), text("parsed"), int(1)])
        );
        assert!(response.messages.is_empty());
        assert!(s.pending_input_request().is_none());
    }
}

#[test]
fn scan_owns_a_postorder_suffix_across_repeated_input_and_throw() {
    compare(
        r#"v=0; {Scan[Function[x,(InputString["item"]; v=10*v+x)], {{1,2},{3}}, {2}], v}"#,
        &[("item", ""), ("item", ""), ("item", "")],
        list(vec![Expr::system_symbol("Null"), int(123)]),
    );
    compare(
        r#"v=0; {Catch[Scan[Function[x,(v=v+1; InputString["before"]; Throw[x])], {{7,8}}, {2}]],v}"#,
        &[("before", "")],
        list(vec![int(7), int(1)]),
    );
}

#[test]
fn option_reads_follow_each_consumers_validation_order() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.eval_request(r#"Unprotect[Depth,Level]; SetOptions[Depth,Heads:>(InputString["before"];True)]; SetOptions[Level,Heads:>(InputString["after"];True)]"#).unwrap();
        let failure = s.eval_request("Depth[]").unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::InputRequired {request} if request.prompt=="before")
        );
        let depth = s.resume_eval_request_with_input("").unwrap();
        let level = s.eval_request("Level[]").unwrap();
        for (name, result) in [("Depth", depth), ("Level", level)] {
            assert_eq!(result.value, Expr::call(Expr::system_symbol(name), vec![]));
            assert!(matches!(result.messages.as_slice(), [m] if m.symbol==name && m.tag=="argtu"));
        }
        let failure = s.eval_request("Level[f[7],{1}]").unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::InputRequired {request} if request.prompt=="after")
        );
        assert_eq!(
            s.resume_eval_request_with_input("").unwrap().value,
            list(vec![Expr::symbol("f"), int(7)])
        );
        assert!(s.pending_input_request().is_none());
    }
}

// A declining second guard resumes at the *same* input position. The
// shorter fallback must consume its own width, and only accepted matches
// spend the per-string limit. Compare traces and prompts across VM pauses.
#[test]
fn guarded_replace_resumes_options_guards_and_outputs_in_order() {
    compare(
        r#"
        seen = {};
        rules = {
            "猫x" :> (((AppendTo[seen, 3]; InputString["hit"]) /; (AppendTo[seen, 1]; True))
                /; (AppendTo[seen, 2]; SameQ[InputString["take"], "yes"])),
            "猫" :> (AppendTo[seen, 4]; InputString["fallback"])
        };
        {StringReplace[{"--猫x猫x", "猫x!"}, rules, 1,
            IgnoreCase :> (InputString["option"]; False)], seen}
        "#,
        &[
            ("option", ""),
            ("take", "no"),
            ("fallback", "Y"),
            ("take", "yes"),
            ("hit", "X"),
        ],
        list(vec![
            list(vec![text("--Yx猫x"), text("X!")]),
            list(vec![int(1), int(2), int(4), int(1), int(2), int(3)]),
        ]),
    );
}

#[test]
fn changed_option_domain_stops_before_the_next_delayed_read() {
    let mut s = session();
    s.eval_request(r#"hits=0; Unprotect[StringMatchQ]; SetOptions[StringMatchQ,IgnoreCase:>(InputString["first"];True)]"#).unwrap();
    let failure = s
        .eval_request(
            r#"StringMatchQ["a", "A", IgnoreCase:>(hits=1; InputString["unissued"];False)]"#,
        )
        .unwrap_err();
    assert!(
        matches!(failure.error,SessionRequestError::InputRequired {request} if request.prompt=="first")
    );
    // Even an identical set of members represents a new generation.
    s.install_option_reentry_domain(s.certified_option_reentry_domain());
    let response = s.resume_eval_request_with_input("").unwrap();
    assert_eq!(response.value, Expr::system_symbol("$Failed"));
    assert!(
        matches!(response.messages.as_slice(), [m] if m.symbol=="General" && m.tag=="optreentry" && m.text.contains("changed"))
    );
    assert_eq!(s.eval_request("hits").unwrap().value, int(0));
    assert!(s.pending_input_request().is_none());
}

#[test]
fn each_return_belongs_to_one_callback_across_input_and_cleanup() {
    // The first return must resume the traversal at the second element.
    // Cleanup runs once per element, including on a return after a pause.
    for (source, expected) in [
        (
            r#"hits=0;{Scan[Function[x,WithCleanup[(InputString["step"];Return[x+10]),hits++]],{1,2}],hits}"#,
            list(vec![Expr::system_symbol("Null"), int(2)]),
        ),
        (
            r#"hits=0;{Map[Function[x,WithCleanup[(InputString["step"];Return[x+10]),hits++]],{1,2}],hits}"#,
            list(vec![list(vec![int(11), int(12)]), int(2)]),
        ),
        (
            r#"hits=0;{Fold[Function[{a,x},WithCleanup[(InputString["step"];Return[a+x]),hits++]],3,{1,2}],hits}"#,
            list(vec![int(6), int(2)]),
        ),
    ] {
        compare(
            source,
            &[("step", "one"), ("step", "two")],
            expected.clone(),
        );
        let mut s = session();
        s.enable_tracing(false);
        for reply in ["one", "two", "sentinel"] {
            s.queue_input_response(reply);
        }
        s.vm_pause_handle().unwrap().request_pause();
        let mut result = s.eval_request(source);
        let mut steps = 0;
        while matches!(&result, Err(f) if f.error==SessionRequestError::Paused) {
            steps += 1;
            assert!(steps < 1000, "{source}");
            result = s.resume_paused_vm_request(true);
        }
        assert!(steps > 1);
        assert_eq!(result.unwrap().value, expected, "{source}");
        assert_eq!(
            s.eval_request("InputString[]").unwrap().value,
            text("sentinel")
        );
    }
}

// A dependency may select the runtime VM without selecting the stdlib's
// other VM families. A real install still owns the static product check.
#[test]
fn nested_static_product_rejects_before_the_first_bound_or_read() {
    use rum_runtime::EvalTerminationReason;
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.set_generated_element_limit(5);
        s.set_iteration_work_limit(4);
        s.eval_request("i=73").unwrap();
        s.queue_input_response("sentinel");
        // Checking just the first bound would instead hit the work limit.
        let done = s
            .eval_request(r#"Table[InputString["body"],{i,5},{i,2}]"#)
            .unwrap();
        assert_eq!(
            done.termination,
            Some(EvalTerminationReason::GeneratedElementLimit),
            "breakpoint={breakpoint}"
        );
        assert!(
            matches!(done.messages.as_slice(), [m] if m.symbol == "General" && m.tag == "reslim")
        );
        assert_eq!(s.eval_request("i").unwrap().value, int(73));
        assert_eq!(
            s.eval_request("Table[InputString[],{i,1}]").unwrap().value,
            list(vec![text("sentinel")])
        );
    }
}
