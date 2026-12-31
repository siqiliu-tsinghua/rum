//! A refused freeze must retire the borrowed VM and run its cleanup
//! before the error returns to the native handler.
use super::*;

fn refuse_with_child<const DRIFT: bool>(
    s: &mut Session,
    _: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    s.with_retained_cursor(Arc::new(probe_state(32)), |s, turn, mut state| {
        let before = observe(s);
        assert!(matches!(
            s.evaluate(args[0].clone()),
            Err(EvalError::InputRequired { .. })
        ));
        assert!(s.pending_suspension.is_some());
        assert!(s.vm_input_slot().is_some());
        if args.len() == 2 {
            // Exercise the case where the borrowed child has already
            // reserved its return position and queued its guards.
            let before = s.vm_input_slot().unwrap();
            s.reserve_vm_child();
            let after = s.vm_input_slot().unwrap();
            assert_eq!(before.0, after.0);
            assert!(after.1 > before.1);
        }
        let original_limit = s.current_memory_limit;
        if DRIFT {
            // Bypass the sealed edit to simulate a driver losing one byte.
            Arc::get_mut(&mut state).unwrap().value = Expr::string("x".repeat(33));
        } else {
            s.current_memory_limit = Some(admission(s) + probe_shell() - 1);
        }
        let error = s
            .freeze_retained_cursor::<_, ProbeFrame>(turn, &state)
            .unwrap_err();
        if !DRIFT {
            assert!(
                matches!(error, EvalError::MemoryConstraintExceeded { limit }
                if Some(limit) == s.current_memory_limit)
            );
        }
        s.current_memory_limit = original_limit;
        assert_eq!(s.prints.len(), 1);
        assert!(
            s.pending_suspension.is_none(),
            "freeze must drain the child"
        );
        assert!(s.vm_input_slot().is_none());
        assert!(s.pending_input_request().is_none());
        assert!(s.abandonment_worklist.is_empty());
        assert_eq!(s.retained_cursor_live_entries(), (1, 0));
        assert_eq!(s.retained_cursor_discipline(), Ok(()));
        assert_eq!(observe(s).bytes, before.bytes);
        assert_eq!(observe(s).live, before.live);
        Err(error)
    })
}

#[test]
fn freeze_drift_retires_the_live_native_child_and_runs_guest_cleanup() {
    for extra in ["", ", reserved"] {
        check_guest_cleanup::<true>(extra);
    }
}

#[test]
fn freeze_shell_refusal_retires_the_live_native_child_and_runs_guest_cleanup() {
    for extra in ["", ", reserved"] {
        check_guest_cleanup::<false>(extra);
    }
}

fn check_guest_cleanup<const DRIFT: bool>(extra: &str) {
    let mut s = crate::runtime::test_builtins::session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(1_000_000_000);
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "RefuseCursor",
        "Test a refused freeze.",
        HoldAttribute::HoldAll,
        refuse_with_child::<DRIFT>,
        MemoryGrowthContract::Delegated,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "CursorCleanup",
        "Observe the guest cleanup during retirement.",
        |s, _, _| {
            assert!(s.abandonment_active);
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            s.push_print("drained cursor child")?;
            Ok(Expr::small_integer(71))
        },
        MemoryGrowthContract::Delegated,
    ));
    let result = s.eval_request(&format!(
        r#"RefuseCursor[WithCleanup[InputString["cursor"], CursorCleanup[]]{extra}]"#,
    ));
    let prints = if DRIFT {
        let failure = result.unwrap_err();
        let expected = EvalError::VmError("retained cursor byte accounting drifted".into());
        assert!(
            matches!(failure.error, SessionRequestError::Other { ref message }
            if message == &expected.to_string()),
            "{failure:?}"
        );
        failure.prints
    } else {
        let done = result.unwrap();
        assert_eq!(done.termination, Some(EvalTerminationReason::MemoryLimit));
        assert_eq!(done.messages.len(), 1);
        assert_eq!(done.messages[0].tag, "memlim");
        done.prints
    };
    s.assert_terminal_request_owners();
    assert!(s.pending_suspension.is_none() && s.resuming_suspension.is_none());
    assert_eq!(s.retained_cursor_live_entries(), (0, 0));
    assert_eq!(observe(&s).bytes, Some(0));
    assert_eq!(observe(&s).live, 0);
    assert_eq!(prints, ["drained cursor child"]);
    assert_eq!(s.eval_request("71").unwrap().value, Expr::small_integer(71));
}
