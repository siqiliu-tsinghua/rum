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
    let mut s = session(true);
    s.register_builtin(BuiltinSpec::ordinary(
        "FoldList",
        "replacement",
        |_, _, _| panic!("entered replaced native loop"),
        MemoryGrowthContract::Incremental,
    ));
    let wait = s
        .eval_request(r#"FoldList[Plus,InputString["seed"],{1}]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let rejected = s.resume_eval_request_with_input("seed").unwrap_err();
    assert!(
        matches!(rejected.error,SessionRequestError::Other{message} if message.contains("unsupported handler"))
    );
    let wait = s
        .eval_request(r#"Select[{1},Function[x,(InputString["predicate"];Factorial[x])]]"#)
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    let rejected = s.resume_eval_request_with_input("").unwrap_err();
    assert!(
        matches!(rejected.error,SessionRequestError::Other{message} if message.contains("unsupported call") && message.contains("Factorial"))
    );
    assert!(s.pending_input_request().is_none());

    for head in ["Fold", "Function"] {
        let mut s = session(true);
        s.enable_tracing(false);
        s.register_builtin(BuiltinSpec::ordinary(
            head,
            "replacement",
            |_, _, _| panic!("entered replaced compiled callback"),
            MemoryGrowthContract::Incremental,
        ));
        let failure = s
            .eval_request("Fold[Function[{a,b},a+b],0,{1,2}]")
            .unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::Other { message }
            if message.contains("unsupported handler") && message.contains(head))
        );
    }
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
    for vm in [false, true] {
        let mut s = session(vm);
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
    let mut walker = session(false);
    walker.enable_tracing(false);
    let expected = walker.eval_request(source).unwrap();
    assert_eq!(expected.value, list(vec![int(2)]));

    let mut vm = session(true);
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
