use super::*;

#[test]
fn fixed_prefix_advances_without_moving_the_unmatched_tail() {
    const WIDTH: usize = 128;
    let s = Session::new();
    let integer = MatcherNode::Blank {
        head_constraint: Some(system_expr("Integer")),
    };
    for tail in [
        MatcherArg::Sequence(CompiledSequencePattern {
            min_len: 1,
            max_len: None,
            matcher: integer.clone(),
            name: None,
            checks: vec![],
            greediness: SequenceGreediness::Shortest,
        }),
        MatcherArg::Optional(CompiledOptionalPattern {
            inner: Box::new(MatcherArg::Single(integer.clone())),
            default: CompiledOptionalDefault::Explicit(Expr::small_integer(0)),
        }),
    ] {
        let mut args = vec![MatcherArg::Single(integer.clone()); WIDTH];
        args.push(tail);
        let head = system_expr("List");
        let value = Expr::call(head.clone(), vec![Expr::small_integer(1); WIDTH + 1]);
        let call = MatcherNode::Call {
            head: Box::new(MatcherNode::Exact(head)),
            args,
        };
        let mut c = Reconstruction::with_work(Work::Boolean, 0);
        c.matched = true;
        c.work.push(Work::Match(Test::Node(call, value)));
        let mut values = Vec::new();
        let mut turns = 0;
        let mut previous = None;
        let mut moves = (0, 0);
        // Observe the final slots through the cursor, without holding an
        // extra owner. Shifting patterns or copying suffixes moves them.
        while turns <= WIDTH {
            let Some(Work::Match(test)) = c.work.pop() else {
                panic!("prefix ended after {turns} turns");
            };
            if let Test::Argument(arg) = &test {
                let Argument::Ordered(patterns, parts, ..) = &**arg else {
                    panic!("unexpected choice in prefix");
                };
                let pattern = std::ptr::from_ref(patterns.iter().next_back().unwrap());
                let part = std::ptr::from_ref(parts.last().unwrap());
                if let Some((p, v)) = previous {
                    moves.0 += usize::from(p != pattern);
                    moves.1 += usize::from(v != part);
                }
                previous = Some((pattern, part));
                turns += 1;
            }
            c.test(&s, test, &mut values).unwrap();
        }
        assert_eq!(moves, (0, 0), "pattern and value tail moves");
        while let Some(Work::Match(test)) = c.work.pop() {
            c.test(&s, test, &mut values).unwrap();
        }
        assert!(c.matched);
    }
}

#[test]
fn fixed_prefix_preserves_poll_turns_and_cancellation() {
    use crate::runtime::test_builtins::session_with_test_control_builtins;
    use crate::runtime::vm::reconstruct::probe::exact::observe;

    for width in [1, 32, 128] {
        let args = "1,".repeat(width);
        let patterns = "_Integer,".repeat(width);
        let source = format!("MatchQ[f[{args}2], f[{patterns}__Integer]]");
        let mut s = session_with_test_control_builtins();
        let (result, log) = observe(None, None, || s.eval_request(&source).unwrap());
        assert_eq!(result.value, system_expr("True"));
        // Call and head, two turns per Single, then the sequence, its one
        // item, the empty suffix and the Boolean.
        assert_eq!(log.polls, [2 * width + 6]);
        let _cancel = s.request_cancel_handle();
        let (result, log) = observe(None, Some(width + 2), || s.eval_request(&source).unwrap());
        assert_eq!(result.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(log.polls, [width + 2]);
        assert_eq!(s.eval_request(&source).unwrap().value, system_expr("True"));
    }
}

#[test]
fn fixed_prefix_checks_run_before_arity_failure_and_stop_on_first_miss() {
    let mut s = test_builtins::session_with_test_control_builtins();
    let result = s
        .eval_request(
            r#"log=0; record[x_] := (log=10*log+x; True);
           {MatchQ[f[1,2], f[_Integer?record, (y_Integer /; record[y]), _Integer, __Integer]],
            MatchQ[f[3,4,5,6], f[_Integer?record, 99, _Integer?record, __Integer]],
            MatchQ[f[7,8,9], f[_Integer?record, Optional[z_Integer,0]]], log}"#,
        )
        .unwrap();
    assert_eq!(result.value.to_string(), "List[False, False, False, 1237]");
    assert!(result.messages.is_empty());
}

#[test]
fn fixed_prefix_can_suspend_before_a_later_arity_failure() {
    let mut s = test_builtins::session_with_test_control_builtins();
    let failure = s
        .eval_request(r#"MatchQ[f[1], f[(_ /; MatchQ[InputString["first"],"yes"]), 2, __]]"#)
        .unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("first"),
        }
    );
    let done = s.resume_eval_request_with_input("yes").unwrap();
    assert_eq!(done.value, system_expr("False"));
    assert!(done.messages.is_empty());
}

#[test]
fn fixed_prefix_keeps_optional_defaults_and_sequence_retry_order() {
    let mut s = test_builtins::session_with_test_control_builtins();
    s.eval_request("Default[f,3]=17").unwrap();
    for (source, expected) in [
        ("f[1,2] /. f[a_,b_,z_.] :> {a,b,z}", "List[1, 2, 17]"),
        (
            "f[1,2,3] /. f[a_,b_,Optional[z_,8],rest__] :> {a,b,z,{rest}}",
            "List[1, 2, 8, List[3]]",
        ),
        (
            "f[1,2,3,4] /. f[a_,b_,Optional[z_,8],rest__] :> {a,b,z,{rest}}",
            "List[1, 2, 3, List[4]]",
        ),
        (
            "ReplaceList[f[1,2,3,4,5], f[a_,b_,Longest[x__],y__] :> {{x},{y}}]",
            "List[List[List[3, 4], List[5]], List[List[3], List[4, 5]]]",
        ),
        (
            "ReplaceList[f[1,2,3,4,5], f[a_,PatternSequence[b_,Shortest[x__]],y__] :> {{x},{y}}]",
            "List[List[List[3], List[4, 5]], List[List[3, 4], List[5]]]",
        ),
        (
            "MatchQ[f[1,2,3,4,5], f[1,2,Repeated[_Integer,{1,2}]]]",
            "False",
        ),
        ("MatchQ[f[1,2,3], f[1,2,Repeated[_Integer,{2,3}]]]", "False"),
        (
            "MatchQ[f[1,2,3,4], f[1,2,Repeated[_Integer,{2,3}]]]",
            "True",
        ),
    ] {
        let result = s.eval_request(source).unwrap();
        assert_eq!(result.value.to_string(), expected, "{source}");
        assert!(result.messages.is_empty(), "{source}");
    }
}

#[test]
fn fixed_prefix_resumes_in_order_across_an_optional_retry() {
    let mut s = test_builtins::session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = s.eval_request(
        r#"log=0; record[x_] := (log=10*log+x; True);
        {Replace[f[1,2,3,4], f[a_?record, (b_ /; MatchQ[InputString["prefix"],"ok"]),
              c_?record, Optional[d_,9], (e__ /; MatchQ[InputString["tail"],"ok"])]
              :> {a,b,c,d,{e}}],log}"#,
    );
    for prompt in ["prefix", "tail"] {
        let failure = result.unwrap_err();
        assert_eq!(
            failure.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new(prompt),
            }
        );
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input("ok");
    }
    let done = result.unwrap();
    assert_eq!(
        done.value.to_string(),
        "List[List[1, 2, 3, 9, List[4]], 13]"
    );
    assert!(done.messages.is_empty());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}
