use super::*;

#[test]
fn clear_and_clear_all_clear_many_targets_like_the_walker() {
    // The microbench setup clears 88 symbols in one call. ClearAll is held,
    // so every operand arrives as a literal symbol on the native lane.
    let names: Vec<String> = (0..88).map(|i| format!("cl{i}")).collect();
    let setup = names
        .iter()
        .map(|name| format!("{name}[x_] := x + 1"))
        .collect::<Vec<_>>()
        .join("; ");
    let targets = names.join(", ");
    let cl0 = Expr::Atom(Atom::Symbol(Symbol::from_name("cl0")));
    let cl87 = Expr::Atom(Atom::Symbol(Symbol::from_name("cl87")));
    let cleared = list(vec![
        Expr::call(cl0.clone(), vec![int(1)]),
        Expr::call(cl87.clone(), vec![int(1)]),
        cl0,
        cl87,
    ]);
    let source = format!("{setup}; ClearAll[{targets}]; {{cl0[1], cl87[1], cl0, cl87}}");
    compare(&source, &[], cleared.clone());

    let source = format!("{setup}; Clear[{targets}]; {{cl0[1], cl87[1], cl0, cl87}}");
    compare(&source, &[], cleared);

    // Clear keeps the definition's attributes; ClearAll drops user attributes too.
    compare(
        "f[x_] := x + 1; SetAttributes[f, Listable]; Clear[f]; {f[1], Attributes[f]}",
        &[],
        list(vec![
            Expr::call(
                Expr::Atom(Atom::Symbol(Symbol::from_name("f"))),
                vec![int(1)],
            ),
            Expr::call(
                Expr::system_symbol("List"),
                vec![Expr::system_symbol("Listable")],
            ),
        ]),
    );
    compare(
        "f[x_] := x + 1; SetAttributes[f, Listable]; ClearAll[f]; {f[1], Attributes[f]}",
        &[],
        list(vec![
            Expr::call(
                Expr::Atom(Atom::Symbol(Symbol::from_name("f"))),
                vec![int(1)],
            ),
            Expr::call(Expr::system_symbol("List"), vec![]),
        ]),
    );
}

#[test]
fn typed_definition_patterns_match_the_walker() {
    // Dynamically evaluated SetDelayed accepts typed blanks. A non-matching
    // type leaves the call unevaluated; the reference is the reference.
    compare("f[x_Integer] := x + 1; f[2]", &[], int(3));
    compare(
        "f[x_Integer] := x + 1; f[\"a\"]",
        &[],
        Expr::call(
            Expr::Atom(Atom::Symbol(Symbol::from_name("f"))),
            vec![text("a")],
        ),
    );
    compare("f[x_String] := x; f[\"a\"]", &[], text("a"));
    compare(
        "f[x_Integer, y_String] := {x, y}; f[2, \"a\"]",
        &[],
        list(vec![int(2), text("a")]),
    );
}

#[test]
fn native_lane_builtins_used_by_the_microbench_match_the_walker() {
    compare(r#"StringJoin["a", "b"]"#, &[], text("ab"));
    compare(r#"StringLength["abc"]"#, &[], int(3));
    compare(r#"StringRepeat["ab", 2]"#, &[], text("abab"));
    compare(r#"StringTrim["  a  "]"#, &[], text("a"));
    compare("ToString[12]", &[], text("12"));
    compare(
        r#"Symbol["zz"]"#,
        &[],
        Expr::Atom(Atom::Symbol(Symbol::from_name("zz"))),
    );
    compare("Keys[<|1 -> 2, 3 -> 4|>]", &[], list(vec![int(1), int(3)]));
    compare("Last[{1, 2}]", &[], int(2));
    compare(
        r#"CharacterRange["a", "c"]"#,
        &[],
        list(vec![text("a"), text("b"), text("c")]),
    );
    compare(
        "AssociationThread[{1, 2} -> {3, 4}]",
        &[],
        Expr::call(
            Expr::system_symbol("Association"),
            vec![
                Expr::call(Expr::system_symbol("Rule"), vec![int(1), int(3)]),
                Expr::call(Expr::system_symbol("Rule"), vec![int(2), int(4)]),
            ],
        ),
    );
    compare("D[x^2, x] /. x -> 3", &[], int(6));
    // Derivative operators are inert in rum; the reference leaves them alone.
    let derivative = Expr::call(Expr::system_symbol("Derivative"), vec![int(1)]);
    let sin_head = Expr::call(
        derivative,
        vec![Expr::Atom(Atom::Symbol(Symbol::from_name("Sin")))],
    );
    let expected = Expr::call(
        sin_head,
        vec![Expr::Atom(Atom::Symbol(Symbol::from_name("x")))],
    );
    compare("Derivative[1][Sin][x]", &[], expected);
    // A Times whose operands include inert derivative applications.
    let x = Expr::Atom(Atom::Symbol(Symbol::from_name("x")));
    let sinx = Expr::call(
        Expr::Atom(Atom::Symbol(Symbol::from_name("Sin"))),
        vec![x.clone()],
    );
    let dsin = Expr::call(
        Expr::call(
            Expr::call(Expr::system_symbol("Derivative"), vec![int(1)]),
            vec![Expr::Atom(Atom::Symbol(Symbol::from_name("Sin")))],
        ),
        vec![x.clone()],
    );
    compare(
        "D[Sin[x]^2, x]",
        &[],
        Expr::call(Expr::system_symbol("Times"), vec![int(2), sinx, dsin]),
    );
}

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
    let residual = session()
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
        for breakpoint in [false, true] {
            let mut s = delivery(breakpoint);
            s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
            runs.push(s.eval_request(&source).unwrap());
            assert_eq!(runs.last().unwrap().value, Expr::system_symbol("$Failed"));
            assert!(s.pending_input_request().is_none());
        }
        assert_eq!(runs[0], runs[1]);
        // A fresh ordinary override at the held row runs by its own
        // contract: 42, without the canonical held branch or its guest work.
        let mut vm = session();
        vm.register_builtin(BuiltinSpec::ordinary(
            name,
            "",
            |_, _, _| Ok(int(42)),
            MemoryGrowthContract::NonAmplifying,
        ));
        let done = vm.eval_request(&source).unwrap();
        assert_eq!(done.value, int(42));
        assert!(vm.pending_input_request().is_none());
    }
    // A compiled held row replaced after the pause is refused at issue; the
    // canonical denial and the guest read never run.
    let mut vm = session();
    vm.vm_pause_handle().unwrap().request_pause();
    let paused = vm.eval_request("If[True,InputString[]]").unwrap_err();
    assert_eq!(paused.error, SessionRequestError::Paused);
    vm.register_builtin(BuiltinSpec::ordinary(
        "If",
        "",
        |_, _, _| Ok(int(42)),
        MemoryGrowthContract::NonAmplifying,
    ));
    let mut stale = vm.resume_paused_vm_request(true);
    let mut steps = 0;
    while matches!(&stale, Err(wait) if wait.error == SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 50, "paused held row did not advance");
        stale = vm.resume_paused_vm_request(true);
    }
    let stale = stale.unwrap_err();
    assert!(
        matches!(stale.error, SessionRequestError::Other { ref message }
            if message.contains("stale VM binding for If")),
        "{:?}",
        stale.error
    );
    assert!(vm.pending_input_request().is_none());
}

#[test]
fn if_evaluates_its_unheld_test_before_capability_denial() {
    let mut runs = Vec::new();
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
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
        let reference = run(source, plan, false, false);
        assert_eq!(reference.0, direct);
        assert_eq!(run(source, plan, true, true).0, direct, "{source}");
        assert_eq!(run(source, plan, true, false), reference, "{source}");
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
        for breakpoint in [false, true] {
            for queued in [false, true] {
                let mut s = delivery(breakpoint);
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
