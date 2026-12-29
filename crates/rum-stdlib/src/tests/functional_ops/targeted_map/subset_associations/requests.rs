use super::{ROUTES, check, core_session, installed};
use rum_runtime::{EvalTerminationReason, SessionRequestError};

#[test]
fn preflight_reports_value_paths_before_the_operator() {
    let mut s = core_session();
    let a = "<|x->1,y->2|>";
    let rules = (1..=40)
        .map(|i| format!("{i}->{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let wide = format!("<|{rules}|>");
    for (owner, spec, text) in [
        (a, "{1,-2}", "Duplicate subset path List[1] is not allowed."),
        // Indexed validation must choose the first conflicting pair in path order.
        (
            wide.as_str(),
            "{All,Key[2],Key[1]}",
            "Duplicate subset path List[1] is not allowed.",
        ),
        (
            a,
            "{1,Key[x]}",
            "Duplicate subset path List[1] is not allowed.",
        ),
        (
            a,
            "{Key[x],Key[x]}",
            "Duplicate subset path List[1, 2] is not allowed.",
        ),
        (
            a,
            "{{3},{1},{1}}",
            "Duplicate subset path List[1] is not allowed.",
        ),
        (
            a,
            "{{1},{1,1}}",
            "Overlapping subset paths List[1] and List[1, 1] are not allowed.",
        ),
        (
            a,
            "{{1,2},1}",
            "Overlapping subset paths List[1, 2] and List[1] are not allowed.",
        ),
        (
            a,
            "{{3},{3,1}}",
            "Overlapping subset paths List[3] and List[3, 1] are not allowed.",
        ),
        (
            a,
            "{{1,1}}",
            "Path List[1, 1] cannot be used because part 1 of 1 does not exist.",
        ),
        (
            a,
            "{{-1,-2}}",
            "Path List[-1, -2] cannot be used because part -2 of 2 does not exist.",
        ),
        (
            "3",
            "{{0,1}}",
            "Path List[0, 1] cannot be used because part 1 of Integer does not exist.",
        ),
        (
            a,
            "3",
            "Path List[3] cannot be used because part 3 of Association[Rule[x, 1], Rule[y, 2]] does not exist.",
        ),
        (
            "Hold[Association[x->4,y:>5,x->6]]",
            "{{1,-3}}",
            "Path List[1, -3] cannot be used because part -3 of Association[Rule[x, 4], RuleDelayed[y, 5], Rule[x, 6]] does not exist.",
        ),
        (
            "Hold[Association[Other`x->4,y:>g[Other`a,h[1]],System`z:>u::val]]",
            "{{1,-4}}",
            "Path List[1, -4] cannot be used because part -4 of Association[Rule[Other`x, 4], RuleDelayed[y, g[Other`a, h[1]]], RuleDelayed[z, u::val]] does not exist.",
        ),
    ] {
        let source = format!("SubsetMap[Function[Print[1]],{owner},{spec}]");
        let r = s.eval_request(&source).unwrap();
        assert!(r.prints.is_empty(), "{source}");
        assert_eq!(r.value, s.lower_text(owner).unwrap(), "{source}");
        assert_eq!(r.messages.len(), 1, "{source}");
        let m = &r.messages[0];
        assert_eq!(
            (&*m.symbol, &*m.tag, &*m.text),
            ("SubsetMap", "path", text),
            "{source}"
        );
    }
    check(
        &mut s,
        "SubsetMap[Function[{8}],<|x->1,y->2|>,{Key[absent],2}]",
        "<|x->1,y->8|>",
    );
    check(
        &mut s,
        "SubsetMap[Reverse,Hold[Association[{x->1,y->2}]],{{1,All,4}}]",
        "Hold[Association[{x->1,y->2}]]",
    );
}

#[test]
fn malformed_requests_keep_the_original_call_and_argument_messages() {
    let mut s = core_session();
    for (source, tag, text) in [
        (
            "SubsetMap[Reverse]",
            "argtu",
            "expected between 2 and 3 argument(s), got 1",
        ),
        (
            "SubsetMap[Function[Print[1]],<|x->1,y->2|>,{1,bad}]",
            "argform",
            "expected an exact part specification or list of exact part specifications as the third argument",
        ),
    ] {
        let r = s.eval_request(source).unwrap();
        assert!(r.prints.is_empty());
        assert_eq!(r.value, s.lower_text(source).unwrap());
        assert_eq!(r.messages.len(), 1);
        let m = &r.messages[0];
        assert_eq!((&*m.symbol, &*m.tag, &*m.text), ("SubsetMap", tag, text));
    }
}

#[test]
fn grouped_held_keys_stay_physical_with_empty_branches() {
    for name in ROUTES {
        let mut s = installed(name);
        s.set_generated_element_limit(0);
        for spec in [
            "{{1,Key[x]}}",
            "{{1,{Key[x],Span[2,1,1]}}}",
            "{{1,{Span[2,1,1],Key[x]}}}",
            "{{1,Key[x]},{1,Span[2,1,1]}}",
            "{{1,Key[x]},{1,All,9}}",
        ] {
            // The historical raw path [1,1,2] addresses the second List item.
            check(
                &mut s,
                &format!("{name}[Function[{{91}}],Hold[Association[{{x->4,y:>5,x->6}}]],{spec}]"),
                "Hold[Association[{x->4,91,x->6}]]",
            );
        }
        // Positional descent succeeds through g and h but yields no terminal paths.
        let owner = "Hold[Association[{x->4,y:>5,x->g[h[{a,b}]]}]]";
        let spec = "{{1,1,1,1,Span[2,1,1]},{1,Key[x]}}";
        check(
            &mut s,
            &format!("{name}[Function[{{91}}],{owner},{spec}]"),
            "Hold[Association[{x->4,91,x->g[h[{a,b}]]}]]",
        );
        check(
            &mut s,
            &format!(
                "{name}[Reverse,Hold[Association[x->1,y:>2,x->3]],{{{{1,Key[x]}},{{1,Key[y]}}}}]"
            ),
            "Hold[Association[x->2,y:>1,x->3]]",
        );
        // Here the second raw address is missing. All reads precede the operator.
        let fallback = format!(
            "{name}[Function[InputString[]],Hold[Association[{{x->1,y:>2,x->3}}]],{{{{1,Key[x]}},{{1,Key[y]}}}}]"
        );
        check(&mut s, &fallback, &fallback);
    }
}

#[test]
fn normalized_slots_are_charged_before_the_operator() {
    for name in ROUTES {
        let mut s = installed(name);
        let owner = "Hold[Association[{x->{1},y->2}]]";
        s.set_generated_element_limit(0);
        for (spec, text) in [
            (
                "{{1,All},{1,1}}",
                "Duplicate subset path List[1, 1] is not allowed.",
            ),
            (
                "{{1,1},{1,1,1}}",
                "Overlapping subset paths List[1, 1] and List[1, 1, 1] are not allowed.",
            ),
        ] {
            let r = s
                .eval_request(&format!("{name}[Function[Print[1]],{owner},{spec}]"))
                .unwrap();
            assert_eq!(r.termination, None);
            assert!(r.prints.is_empty());
            assert_eq!(r.value, s.lower_text(owner).unwrap());
            assert_eq!(r.messages.len(), 1);
            let m = &r.messages[0];
            assert_eq!((&*m.symbol, &*m.tag, &*m.text), ("SubsetMap", "path", text));
        }
        let source = format!(
            "{name}[Function[(Print[1];Reverse[#])],Hold[Association[{{x->1,y->2}}]],{{{{1,All}}}}]"
        );
        s.set_generated_element_limit(1);
        let stopped = s.eval_request(&source).unwrap();
        assert!(stopped.prints.is_empty());
        assert_eq!(
            stopped.termination,
            Some(EvalTerminationReason::GeneratedElementLimit)
        );
        s.set_generated_element_limit(2);
        let done = s.eval_request(&source).unwrap();
        assert_eq!(done.prints, ["1"]);
        assert_eq!(done.value, s.lower_text("Hold[<|x->2,y->1|>]").unwrap());
        assert!(done.messages.is_empty());
    }
}

#[test]
fn callback_and_final_evaluation_resume_once_or_cancel_without_alias_writes() {
    for name in ROUTES {
        let source = format!(
            r#"f[<|x->2,y->1|>]:=(Print["rebuilt"];InputString["final"]);
            a=<|x->1,y->2|>; alias=a;
            MemoryConstrained[{name}[Function[(Print[#];a=0;InputString["op"];Reverse[#])],
                f[a],{{{{1,All}}}}],4194304,blocked]"#
        );
        let mut queued = installed(name);
        queued.queue_input_response("go");
        queued.queue_input_response("done");
        let expected = queued.eval_request(&source).unwrap();
        assert_eq!(expected.value.to_string(), r#""done""#, "{name}");
        assert_eq!(expected.prints, ["{1, 2}", "rebuilt"]);
        assert!(expected.messages.is_empty());
        for cancel in [false, true] {
            let mut s = installed(name);
            let op = s.eval_request(&source).unwrap_err();
            assert!(
                matches!(op.error, SessionRequestError::InputRequired { request } if request.prompt=="op")
            );
            assert_eq!(op.prints, ["{1, 2}"]);
            let shadow = s.accounting_shadow().unwrap();
            assert_eq!(shadow.snapshot().live, 0);
            if cancel {
                s.request_cancel_handle().cancel();
                let done = s.resume_eval_request_with_input("go").unwrap();
                assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
                assert_eq!(done.prints, op.prints);
            } else {
                let last = s.resume_eval_request_with_input("go").unwrap_err();
                assert!(
                    matches!(last.error, SessionRequestError::InputRequired { request } if request.prompt=="final")
                );
                assert_eq!(last.prints, expected.prints);
                let done = s.resume_eval_request_with_input("done").unwrap();
                assert_eq!(done.value, expected.value);
                assert_eq!(done.prints, expected.prints);
                assert!(done.messages.is_empty());
            }
            assert!(s.pending_input_request().is_none());
            assert_eq!(s.active_memory_limit(), None);
            let balance = shadow.snapshot();
            assert!(balance.pushes > 0);
            assert_eq!(balance.pushes, balance.pops);
            assert_eq!(balance.live, 0);
            check(&mut s, "{a,alias}", "{0,<|x->1,y->2|>}");
        }
    }
}
