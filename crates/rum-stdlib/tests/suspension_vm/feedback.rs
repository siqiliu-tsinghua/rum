use super::*;

#[test]
fn feedback_prepares_arguments_in_order_and_retains_trace_through_early_exit() {
    compare(
        r#"SelectFirst[(InputString["source"];{2,3,4}), (InputString["function"]; Function[x,(InputString[x];OddQ[x])]), InputString["default"]]"#,
        &[
            ("source", ""),
            ("function", ""),
            ("default", "unused"),
            ("2", ""),
            ("3", ""),
        ],
        int(3),
    );
    compare(
        r#"FoldList[Function[{a,b},(InputString[b];a+b)], Sequence[0,{1,2}]]"#,
        &[("1", ""), ("2", "")],
        list(vec![int(0), int(1), int(3)]),
    );
}

#[test]
fn feedback_optional_counts_histories_and_residuals() {
    for (source, expected) in [
        ("FoldList[Plus,{2,3,4}]", list(vec![int(2), int(5), int(9)])),
        ("FoldWhile[Plus,0,{1,2,3,4},Function[x,False],1,-1]", int(0)),
        (
            "SequenceFoldList[Function[#1+#2+#3],{1,2},{3,4},3]",
            list(vec![int(1), int(2), int(6), int(12)]),
        ),
        (
            "NestWhileList[Function[x,x+1],0,Function[True],All,2]",
            list(vec![int(0), int(1), int(2)]),
        ),
        (
            "SelectPositions[{1,2,3},OddQ,1]",
            list(vec![list(vec![int(1)])]),
        ),
        (
            "AllTrue[{{1,2},{3,4}},IntegerQ,{2}]",
            Expr::system_symbol("True"),
        ),
        ("Differences[{0,1,4,9},2]", list(vec![int(2), int(2)])),
        ("Dot[{1,2},{{3,4},{5,6}}]", list(vec![int(13), int(16)])),
    ] {
        compare(source, &[], expected);
    }
}

#[test]
fn replacement_feedback_handler_and_unsupported_selected_callback_fail_on_vm() {
    use rum_runtime::{BuiltinSpec, kernel_api::MemoryGrowthContract};
    let mut s = session();
    s.register_builtin(BuiltinSpec::ordinary(
        "FoldList",
        "replacement",
        |_, _, _| Ok(int(99)),
        MemoryGrowthContract::Incremental,
    ));
    let wait = s
        .eval_request(r#"FoldList[Plus,InputString["seed"],{1}]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    // The fresh replacement runs by its own contract after the read: 99 is
    // not a fold result, so the canonical loop did not run.
    let done = s.resume_eval_request_with_input("seed").unwrap();
    assert_eq!(done.value, int(99));
    assert!(done.messages.is_empty());
    // The replaced Factorial runs by its own contract in the resumed
    // predicate; 6 is not True, so the element is dropped.
    s.register_builtin(BuiltinSpec::ordinary(
        "Factorial",
        "replacement",
        |_, _, _| Ok(int(6)),
        MemoryGrowthContract::Incremental,
    ));
    let wait = s
        .eval_request(
            r#"Select[{1},Function[x,(InputString["predicate"];selectedResult=Factorial[x])]]"#,
        )
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let done = s.resume_eval_request_with_input("").unwrap();
    assert_eq!(done.value, list(vec![]));
    assert_eq!(s.eval_request("selectedResult").unwrap().value, int(6));
    assert!(s.pending_input_request().is_none());

    // A deliberate post-read fault still fails the resumed predicate and
    // leaves no pending request behind.
    use rum_runtime::EvalError;
    s.register_builtin(BuiltinSpec::ordinary(
        "Factorial",
        "replacement",
        |_, _, _| Err(EvalError::Abort),
        MemoryGrowthContract::Incremental,
    ));
    let wait = s
        .eval_request(r#"Select[{1},Function[x,(InputString["predicate"];Factorial[x])]]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let faulted = s.resume_eval_request_with_input("").unwrap();
    assert_eq!(faulted.value, Expr::system_symbol("$Aborted"));
    assert!(s.pending_input_request().is_none());

    // A fresh Fold replacement runs by its own contract; the canonical fold
    // loop never runs. A replaced Function head is refused before any body.
    let mut s = session();
    s.enable_tracing(false);
    s.register_builtin(BuiltinSpec::ordinary(
        "Fold",
        "replacement",
        |_, _, _| Ok(int(77)),
        MemoryGrowthContract::Incremental,
    ));
    let done = s.eval_request("Fold[Function[{a,b},a+b],0,{1,2}]").unwrap();
    assert_eq!(done.value, int(77));

    let mut s = session();
    s.enable_tracing(false);
    s.register_builtin(BuiltinSpec::ordinary(
        "Function",
        "replacement",
        |_, _, _| Ok(int(5)),
        MemoryGrowthContract::Incremental,
    ));
    // The replacement returns 5 instead of a function; the canonical fold
    // sees a computed head and refuses before any body or loop runs.
    let failure = s
        .eval_request("Fold[Function[{a,b},a+b],0,{1,2}]")
        .unwrap_err();
    assert!(
        matches!(failure.error, SessionRequestError::Other { message }
        if message.contains("unsupported computed head"))
    );
}

#[test]
fn association_rule_operands_resume_in_order_before_selection() {
    let rule = Expr::call(Expr::system_symbol("Rule"), vec![text("key"), int(1)]);
    let expected = Expr::call(Expr::system_symbol("Association"), vec![rule]);
    compare(
        r#"Select[Association[Rule[InputString["key?"],(InputString["value?"];1)]], IntegerQ]"#,
        &[("key?", "key"), ("value?", "")],
        expected,
    );
}

#[test]
fn fold_prepares_a_later_symbol_after_the_previous_callback_binds_it() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.enable_tracing(false);
        let result = s
            .eval_request("Fold[Function[{a,b},(x=5; b+1)],0,{1,x}]")
            .unwrap();
        assert_eq!(result.value, int(6));
    }
}

#[test]
fn stepping_through_two_rules_on_one_arithmetic_tag_keeps_the_feedback_owner() {
    let source = "d/:Times[-1,d[x_]]:=-x; d/:Plus[d[y_],z_Integer]:=y+z; Differences[{d[1],d[3]}]";
    let mut reference = session();
    reference.enable_tracing(false);
    let expected = reference.eval_request(source).unwrap();
    assert_eq!(expected.value, list(vec![int(2)]));

    let mut vm = session();
    vm.enable_tracing(false);
    vm.vm_pause_handle().unwrap().request_pause();
    let mut result = vm.eval_request(source);
    let mut steps = 0;
    while matches!(&result, Err(wait) if wait.error == SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 100, "feedback did not advance");
        result = vm.resume_paused_vm_request(true);
    }
    assert!(steps > 5);
    assert_eq!(result.unwrap(), expected);
}
