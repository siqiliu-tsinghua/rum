use super::*;
use crate::runtime::profiling::tests::engine_support;

#[test]
fn coincident_ends_deliver_separate_passes_only_when_entered() {
    thread_local! {
        static DELIVERIES: std::cell::RefCell<Vec<Expr>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn sequence_pass(event: &TraceEvent) -> Option<(&Expr, &Expr)> {
        match event {
            TraceEvent::EvaluationPass {
                before: before @ Expr::Call { head, .. },
                after,
            } if is_system_symbol_name(head, "CompoundExpression") => Some((before, after)),
            _ => None,
        }
    }
    let _entry = NativeStackEntry::enter();
    for skip in [false, true] {
        let mut s = vm_session();
        s.enable_tracing(true);
        s.register_builtin(BuiltinSpec::ordinary(
            "Echo",
            "",
            |s, _, _| {
                if let Some((before, _)) = s.trace().iter().filter_map(sequence_pass).last() {
                    DELIVERIES.with_borrow_mut(|seen| seen.push(before.clone()));
                }
                Ok(system_expr("Null"))
            },
            MemoryGrowthContract::NonAmplifying,
        ));
        s.bind_core_vm_builtins();
        let display_expr = s.lower_text("Echo[]").unwrap();
        s.push_accounted_monitor_scope(MonitorScope {
            display_expr,
            evaluation_monitor: None,
            step_monitor: None,
            last_display: None,
        });
        let inner = "CompoundExpression[33,44]";
        let middle = format!("CompoundExpression[22,{inner}]");
        let root = format!("CompoundExpression[11,{middle},55]");
        let mut m = machine(&mut s, &root);
        if skip {
            // Land exactly on both completion ends with a value from before
            // either start. Neither range may claim that value or emit a pass.
            let block = &mut m.program.blocks[m.program.entry];
            let jump = block
                .iter()
                .position(|op| matches!(op, Instruction::Discard))
                .unwrap();
            let last = block
                .iter()
                .position(|op| matches!(op, Instruction::Push(v) if v == &Expr::small_integer(44)))
                .unwrap();
            block[jump] = Instruction::Jump(last + 1);
        }
        assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(55));
        let trace = s.take_trace();
        let passes: Vec<_> = trace
            .iter()
            .filter_map(sequence_pass)
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect();
        let mut expected = Vec::new();
        if !skip {
            expected.push((s.lower_text(inner).unwrap(), Expr::small_integer(44)));
            expected.push((s.lower_text(&middle).unwrap(), Expr::small_integer(44)));
        }
        expected.push((s.lower_text(&root).unwrap(), Expr::small_integer(55)));
        assert_eq!(passes, expected);
        let mut seen = DELIVERIES.take();
        seen.dedup();
        assert_eq!(
            seen,
            expected
                .into_iter()
                .map(|(before, _)| before)
                .collect::<Vec<_>>(),
            "monitor must run between coincident ends"
        );
    }
}

#[test]
fn monitor_delivers_display_step_and_evaluation_before_the_next_operand() {
    thread_local! { static SEEN: Cell<bool> = const { Cell::new(false) }; }
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let step = s.lower_text(r#"Print["step"]"#).unwrap();
    let evaluation = s.lower_text(r#"Print["evaluation"]"#).unwrap();
    s.push_accounted_monitor_scope(MonitorScope {
        display_expr: Expr::string("display"),
        evaluation_monitor: Some(evaluation),
        step_monitor: Some(step),
        last_display: None,
    });
    let mut m = bare(
        &s,
        vec![
            Instruction::Push(Expr::small_integer(1)),
            Instruction::Discard,
            Instruction::Push(Expr::small_integer(2)),
        ],
    );
    let _probe = Probe::install(|s, pc, _, _| {
        if s.monitor_callbacks_enabled {
            match pc {
                0 => s.push_evaluation_pass_trace(&Expr::small_integer(0), &Expr::small_integer(1)),
                1 => {
                    assert_eq!(s.prints(), ["display", "step", "evaluation"]);
                    SEEN.set(true);
                }
                _ => (),
            }
        }
    });
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(2));
    assert!(SEEN.take());
    assert_eq!(s.prints(), ["display", "step", "evaluation"]);
}

#[test]
fn lexical_ranges_match_checked_return_park_resume_and_child_retirement() {
    let run = |memory: bool| {
        let _enabled = engine_support::enabled();
        let mut s = vm_session();
        if memory {
            s.resource_limits.eval_memory_limit = Some(usize::MAX);
        }
        s.eval_request("f[x_]:=InputString[x]").unwrap();
        let wait = s.eval_request("1;2;ValueQ[f[5]];3;4;f[7]").unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("7")
            }
        );
        let parked = Session::logical_profile_test_rows();
        assert!(parked.iter().any(|(_, r)| r[9] > 0));
        assert_eq!(
            s.resume_eval_request_with_input("done").unwrap().value,
            Expr::string("done")
        );
        let rows = Session::logical_profile_test_rows();
        let pauses = Session::logical_profile_test_pauses_for("evaluate.total");
        let retired = Session::logical_profile_test_reasons_for("evaluate.total");
        assert!(pauses > 0 && retired.iter().sum::<u64>() > 0);
        assert!(
            rows.iter()
                .any(|(key, r)| key.contains("prepare_arguments.total") && r[1] > 0)
        );
        assert!(rows.iter().all(|(_, r)| r[9] == 0));
        Session::logical_profile_test_assert_quiescent();
        (parked, rows, pauses, retired)
    };
    assert_eq!(run(false), run(true));
}
