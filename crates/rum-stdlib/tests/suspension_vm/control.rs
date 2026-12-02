use super::*;

#[test]
fn if_and_which_resume_tests_and_only_the_selected_branch() {
    for (source, expected) in [
        (
            r#"If[(InputString["test"]; True), InputString["branch"], Times[2,3]]"#,
            text("b"),
        ),
        (
            r#"If[(InputString["test"]; False), Times[2,3], InputString["branch"]]"#,
            text("b"),
        ),
        (
            r#"If[InputString["test"], Times[2,3], Times[2,3], InputString["branch"]]"#,
            text("b"),
        ),
        (
            r#"Which[(InputString["test"]; False), Times[2,3], True, InputString["branch"]]"#,
            text("b"),
        ),
    ] {
        compare(source, &[("test", "?"), ("branch", "b")], expected);
    }
    compare("If[False,InputString[]]", &[], null());
    compare("Which[False, InputString[]]", &[], null());
    compare(
        "If[InputString[],1,2]",
        &[("", "?")],
        Expr::call(Expr::system_symbol("If"), vec![text("?"), int(1), int(2)]),
    );
    // The changed Which retains the first pair. Its next fixed-point pass
    // evaluates that test again; both the third prompt and its trace matter.
    let which = "Which[(InputString[1];False),0,InputString[2],7]";
    let residual = session(false)
        .lower_text(r#"Which[(InputString[1];False),0,"?",7]"#)
        .unwrap();
    compare(which, &[("1", ""), ("2", "?"), ("1", "")], residual);
}

#[test]
fn logical_rows_short_circuit_across_waits_and_preserve_symbolic_operands() {
    for (head, stop, answer) in [
        ("And", "False", "False"),
        ("Or", "True", "True"),
        ("Nand", "False", "True"),
        ("Nor", "True", "False"),
    ] {
        let source = format!(r#"{head}[InputString["a"], (InputString["b"]; {stop}), Times[2,3]]"#);
        compare(
            &source,
            &[("a", "x"), ("b", "y")],
            Expr::system_symbol(answer),
        );
        compare(
            &format!("{head}[]"),
            &[],
            Expr::system_symbol(if answer == "True" { "False" } else { "True" }),
        );
    }
    compare(
        "Nand[True,InputString[]]",
        &[("", "a")],
        Expr::call(Expr::system_symbol("Not"), vec![text("a")]),
    );
    compare(
        "Or[False,x,InputString[]]",
        &[("", "a")],
        Expr::call(
            Expr::system_symbol("Or"),
            vec![Expr::symbol("x"), text("a")],
        ),
    );
}

#[test]
fn total_returns_generated_arithmetic_to_the_vm_after_its_operand_resumes() {
    compare("Total[{(InputString[];2),3}]", &[("", "x")], int(5));
    compare("Total[{{1,2},{3,4}},2]", &[], int(10));
    compare("Total[{}]", &[], int(0));
}

#[test]
fn held_row_denials_precede_guest_work_and_handler_replacements_fail_closed() {
    use rum_runtime::{BuiltinSpec, kernel_api::MemoryGrowthContract};
    for (name, args) in [
        ("If", "True,InputString[]"),
        ("Which", "InputString[],1"),
        ("And", "InputString[]"),
        ("Or", "InputString[]"),
        ("Nand", "InputString[]"),
        ("Nor", "InputString[]"),
    ] {
        let source = format!("{name}[{args}]");
        let mut runs = Vec::new();
        for vm in [false, true] {
            let mut s = session(vm);
            s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
            runs.push(s.eval_request(&source).unwrap());
            assert_eq!(runs.last().unwrap().value, Expr::system_symbol("$Failed"));
            assert!(s.pending_input_request().is_none());
        }
        assert_eq!(runs[0], runs[1]);
        let mut vm = session(true);
        vm.register_builtin(BuiltinSpec::ordinary(
            name,
            "",
            |_, _, _| Ok(int(42)),
            MemoryGrowthContract::NonAmplifying,
        ));
        assert!(
            matches!(vm.eval_request(&source).unwrap_err().error, SessionRequestError::Other{message} if message.contains("unsupported handler"))
        );
        assert!(vm.pending_input_request().is_none());
    }
}

#[test]
fn if_evaluates_its_unheld_test_before_capability_denial() {
    let mut runs = Vec::new();
    for vm in [false, true] {
        let mut s = session(vm);
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
        let pause = s
            .eval_request("If[InputString[1],InputString[2]]")
            .unwrap_err();
        assert_eq!(
            pause.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("1")
            }
        );
        let done = s.resume_eval_request_with_input("test").unwrap();
        assert_eq!(done.value, Expr::system_symbol("$Failed"));
        assert!(s.pending_input_request().is_none());
        runs.push((pause, done));
    }
    assert_eq!(runs[0], runs[1]);
}

#[test]
fn malformed_conditionals_report_the_walker_diagnostic_and_hold_unselected_arguments() {
    for (source, plan) in [
        ("Which[]", &[][..]),
        ("Which[InputString[]]", &[][..]),
        ("If[]", &[][..]),
        ("If[InputString[1]]", &[("1", "answer")][..]),
        (
            "If[InputString[1],InputString[2],0,0,0]",
            &[("1", "answer")][..],
        ),
    ] {
        let direct = run(source, plan, false, true).0;
        assert!(!direct.messages.is_empty(), "{source}");
        let walker = run(source, plan, false, false);
        assert_eq!(walker.0, direct);
        assert_eq!(run(source, plan, true, true).0, direct, "{source}");
        assert_eq!(run(source, plan, true, false), walker, "{source}");
    }
}

#[test]
fn unselected_branches_do_not_exhaust_the_native_compilation_budget() {
    let held = format!("{}2{}", "f[".repeat(96), "]".repeat(96));
    for source in [
        format!("If[(InputString[];True),1,{held}]"),
        format!("Which[(InputString[];True),1,True,{held}]"),
        format!("And[(InputString[];False),{held}]"),
    ] {
        let mut runs = Vec::new();
        for vm in [false, true] {
            for queued in [false, true] {
                let mut s = session(vm);
                s.set_native_stack_limit(262144);
                let done = if queued {
                    s.queue_input_response("ok");
                    s.eval_request(&source)
                } else {
                    assert!(matches!(
                        s.eval_request(&source).unwrap_err().error,
                        SessionRequestError::InputRequired { .. }
                    ));
                    s.resume_eval_request_with_input("ok")
                }
                .unwrap();
                assert!(done.termination.is_none());
                runs.push(done);
            }
        }
        assert!(runs.windows(2).all(|pair| pair[0] == pair[1]));
    }
}
