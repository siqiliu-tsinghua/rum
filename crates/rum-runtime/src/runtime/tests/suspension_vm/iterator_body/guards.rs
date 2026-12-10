use super::*;

#[test]
fn four_distinct_heads_including_repeated_and_unselected_queries() {
    let four = "({i};Default[f];SetAttributes[f,HoldAll];ClearAttributes[f,HoldAll];{i})";
    for (branch, builds) in [
        (four.to_owned(), 1),
        (format!("({four};OptionValue[f,a])"), 3),
        ("System`UninstalledDataHead[i]".into(), 3),
        ("System`IteratorWitness[i]".into(), 3),
        ("Fold[f,0,{1}]".into(), 3), // Failed callback speculation
        ("Slot[47]".into(), 3),      // A deferred rejection
    ] {
        let mut s = session();
        s.install_vm_feedback_driver(|_, _, _, _, _| panic!("unselected Fold"));
        s.register_builtin(BuiltinSpec::ordinary(
            "IteratorWitness",
            "",
            |_, _, _| panic!("unselected witness"),
            MemoryGrowthContract::NonAmplifying,
        ));
        s.test_vm_bind_oracle_witness("IteratorWitness", None);
        let body = format!("If[False,{branch},i]");
        run(
            &mut s,
            &format!("Table[{body},{{i,3}}]"),
            &body,
            "{1,2,3}",
            (builds, 3),
        );
    }
}

#[test]
fn nested_callback_hold_change_rebuilds_the_enclosing_body() {
    let body = "Map[Function[x,If[i===2,SetAttributes[List,HoldAll],{n=n+1}]],{1}]";
    run(
        &mut session(),
        &format!("Unprotect[List]; n=0; Do[{body},{{i,3}}]; n"),
        body,
        "1",
        (2, 3),
    );
}

#[test]
fn entry_rechecks_driver_availability_dispatch_kind_and_stack_headroom() {
    let _entry = NativeStackEntry::enter();
    for branch in [
        "Map[Function[x,x],{1}]",
        "Fold[Plus[#1,#2]&,0,{1}]",
        "Hold[i]",
        "i",
    ] {
        let mut s = session();
        s.set_native_stack_limit(8 << 20);
        let body = format!(r#"If[i===1,InputString["park"],If[False,{branch},i]]"#);
        let mut m = machine(&mut s, &format!("Table[{body},{{i,2}}]"), &body);
        assert!(matches!(
            m.run_until_input(&mut s),
            Err(EvalError::InputRequired { .. })
        ));
        match branch {
            "Hold[i]" => {
                let mut spec = s
                    .builtin_dispatch_spec_for_symbol(&Symbol::system("Hold"))
                    .unwrap();
                spec.dispatch = match spec.dispatch {
                    BuiltinDispatch::Ordinary => BuiltinDispatch::SpecialForm,
                    _ => BuiltinDispatch::Ordinary,
                };
                s.register_builtin(spec);
            }
            "i" => s.set_native_stack_limit(4 << 20),
            _ if branch.starts_with("Map") => {
                s.install_vm_cursor_driver(|_, _, _| panic!("unselected Map"))
            }
            _ => s.install_vm_feedback_driver(|_, _, _, _, _| panic!("unselected Fold")),
        }
        m.values.push(s.resume_suspended_evaluation("ok").unwrap());
        assert_eq!(
            m.run_until_input(&mut s).unwrap(),
            s.lower_text(r#"{"ok",2}"#).unwrap()
        );
        assert_eq!(counts(&m), (2, 2), "{branch}");
    }
}

#[test]
fn stack_deferred_branch_uses_a_fresh_temporary_on_each_entry() {
    use crate::runtime::vm::bytecode::Instruction;

    let _entry = NativeStackEntry::enter();
    let mut deep = "1".to_owned();
    for _ in 0..100 {
        deep = format!("Plus[{deep},1]");
    }
    let body = format!("If[False,{deep},InputString[]]");
    // Calibrate against the emitted instruction. The native frames differ
    // between debug and release, and the selected branch must still reach input.
    for kib in (4..=256).step_by(4) {
        let mut s = session();
        let mut m = machine(&mut s, &format!("Table[{body},{{2}}]"), &body);
        let body_block = m.program.blocks.len();
        s.set_native_stack_limit(kib << 10);
        match m.run_until_input(&mut s) {
            Err(EvalError::StackLimitExceeded { .. }) => continue,
            Err(EvalError::InputRequired { .. }) => (),
            other => panic!("expected stack refusal or input at {kib} KiB, got {other:?}"),
        }
        let deferred = m.program.blocks[body_block]
            .iter()
            .any(|op| matches!(op, Instruction::EvaluateHeld(..)));
        if !deferred {
            continue;
        }
        let iter = m
            .frames
            .iter_mut()
            .find_map(|frame| match frame {
                Frame::Scope(scope) => scope.iterator_mut(),
                _ => None,
            })
            .unwrap();
        assert!(iter.block.is_none(), "retained a stack-deferred body");
        m.values.push(s.resume_suspended_evaluation("a").unwrap());
        s.queue_input_response("b");
        assert_eq!(
            m.run_until_input(&mut s).unwrap(),
            s.lower_text(r#"{"a","b"}"#).unwrap()
        );
        assert_eq!(counts(&m), (2, 2));
        return;
    }
    panic!("no body reached input with a stack-deferred branch");
}

#[test]
fn hosted_literal_rechecks_the_iterator_guard_at_delivery() {
    let _entry = NativeStackEntry::enter();
    for arm in [false, true] {
        let mut s = session();
        let body = "{n=n+1}";
        let mut m = machine(&mut s, "n=0; Do[{n=n+1},{2}];n", body);
        let mut deliveries = 0;
        for _ in 0..200 {
            s.engine.resume_step(true);
            let outcome = m.run_until_input(&mut s);
            if let Ok(value) = outcome {
                assert_eq!(value, Expr::small_integer(2));
                break;
            }
            assert!(matches!(outcome, Err(EvalError::VmPaused)));
            if let Some(Frame::Scope(scope)) = m.frames.last_mut() {
                if scope.has_pending_literal() {
                    if let Some(iter) = scope.iterator_mut() {
                        if iter.awaiting_body() {
                            assert_eq!(iter.block.is_some(), deliveries == 1);
                            deliveries += 1;
                            if arm && deliveries == 2 {
                                s.current_memory_limit = Some(usize::MAX);
                                s.note_accounting_arm();
                            }
                        }
                    }
                }
            }
        }
        assert!(m.frames.is_empty());
        assert_eq!(deliveries, 2);
        assert_eq!(counts(&m), (1 + usize::from(arm), 2));
    }
}
