use super::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn retired(s: &Session, state: &Weak<Payload>, releases: usize) {
    assert!(s.pending_suspension.is_none());
    assert!(s.resuming_suspension.is_none());
    assert!(state.upgrade().is_none(), "taken payload must have dropped");
    assert_eq!(check_exit(s), Ok(()));
    assert!(empty_ledger(s));
    assert_eq!(s.retention_snapshot().unwrap().releases, releases);
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
}

#[test]
fn exact_wake_reconciles_stale_front_and_refusal_after_take_retires_it() {
    let (mut s, state) = park(Exit::Return);
    let answer = s.resume_vm_boundary(Some("ok")).unwrap();
    assert_eq!(answer, Expr::string("ok"));
    retired(&s, &state, 2);

    let (mut s, state) = park(Exit::WakeShort);
    let refused = s.resume_vm_boundary(Some("short"));
    assert!(matches!(
        refused,
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    retired(&s, &state, 1);
}

#[test]
fn successor_transfer_builds_a_traced_frame_and_leaves_an_empty_queue_empty() {
    // Isolate the transfer from the active receiver that the real delivery
    // loop must keep at the front until resume returns. A raw input owns a
    // real suspension with no receiver attached.
    let mut s = armed(Exit::Successor);
    assert!(matches!(
        s.eval_input_string(&[]),
        Err(EvalError::InputRequired { .. })
    ));
    s.resume_vm_slots::<Expr>(|s| {
        assert!(s.resuming_suspension.as_ref().unwrap().is_empty());
        let state = Payload::new();
        let bytes = state.bytes();
        let turn = s.reestablish_retained_cursor(&state)?;
        let successor =
            s.transfer_retained_cursor(&turn, state, |p| CursorReceiver::new(p, Exit::Return))?;
        assert_eq!(vm_payload_bytes(|v| successor.trace_roots(v)), bytes);
        assert_eq!(check_exit(s), Ok(()));
        assert!(s.resuming_suspension.as_ref().unwrap().is_empty());
        assert!(s.pending_suspension.is_none());
        Ok(Expr::small_integer(1))
    })
    .unwrap();
    assert_eq!(check_exit(&s), Ok(()));
    assert!(s.resuming_suspension.is_none());
}

#[test]
fn successor_shell_exact_fit_installs_once_by_action_and_one_short_never_runs() {
    let (mut s, state) = park(Exit::TransferShort);
    let refused = s.resume_vm_boundary(Some("one"));
    assert!(matches!(
        refused,
        Err(EvalError::MemoryConstraintExceeded { .. })
    ));
    retired(&s, &state, 2);

    let (mut s, state) = park(Exit::Successor);
    let first_slot = s.vm_input_slot().unwrap();
    let parked = s.resume_vm_boundary(Some("one"));
    assert!(
        matches!(parked, Err(EvalError::InputRequired { ref request })
        if request.prompt == "second"),
        "{parked:?}"
    );
    let second_slot = s.vm_input_slot().unwrap();
    assert_ne!(first_slot.0, second_slot.0);
    assert_eq!(first_slot.1, second_slot.1);
    assert_eq!(check_exit(&s), Ok(()));
    assert_eq!(s.retention_snapshot().unwrap().releases, 2);
    let bytes = state.upgrade().unwrap().bytes();
    let mut typed = Vec::new();
    s.pending_suspension
        .as_ref()
        .unwrap()
        .frames
        .visit(|entry| {
            if let EntryRef::Typed(_) = entry {
                typed.push((
                    entry.allocation_bytes(),
                    vm_payload_bytes(|v| entry.trace_roots(v)),
                ));
            }
        });
    assert_eq!(typed, [(shell(), bytes)]);
    assert_eq!(
        s.resume_vm_boundary(Some("two")).unwrap(),
        Expr::string("two")
    );
    retired(&s, &state, 3);
}

#[test]
fn cancellation_error_and_panic_inside_the_wake_preserve_the_exit_and_retire_the_owner() {
    for exit in [Exit::Cancel, Exit::Error, Exit::Panic] {
        let (mut s, state) = park(exit);
        let result = catch_unwind(AssertUnwindSafe(|| s.resume_vm_boundary(Some("go"))));
        match exit {
            Exit::Cancel => assert!(matches!(result, Ok(Err(EvalError::Cancelled)))),
            Exit::Error => assert!(matches!(result, Ok(Err(EvalError::Abort)))),
            Exit::Panic => assert_eq!(
                result.unwrap_err().downcast_ref::<&str>(),
                Some(&"inside cursor wake")
            ),
            _ => panic!("unexpected test case"),
        }
        retired(&s, &state, 2);
    }
}

fn assert_leak_detected(exit: Exit) {
    let (mut s, state) = park(exit);
    let bytes = state.upgrade().unwrap().bytes();
    // Run the same typed delivery below resume_vm_boundary. This deliberately
    // bypasses only the outer wake guard for the completed receiver. Discard
    // the poisoned session, without any manual entry or lease removal.
    let result = s.resume_suspended_evaluation("answer");
    match exit {
        Exit::Return => assert_eq!(result.unwrap(), Expr::string("answer")),
        Exit::Error => assert!(matches!(result, Err(EvalError::Abort))),
        _ => panic!("unexpected test case"),
    }
    assert!(state.upgrade().is_none());
    assert!(s.resuming_suspension.is_none());
    assert_eq!(
        s.retained_cursor_discipline(),
        Ok(()),
        "a leaked lease can still balance"
    );
    assert_eq!(check_exit(&s), Err("unconsumed wake entry"));
    assert_eq!(s.retained_cursor_live_entries(), (0, 1));
    assert!(!empty_ledger(&s));
    let leaked = s.retention_snapshot().unwrap();
    assert_eq!(leaked.live, 1);
    assert_eq!(leaked.bytes, Some(bytes));
    assert_eq!(leaked.releases, 1);
}

#[test]
fn return_without_wake_consumption_trips_exit_and_ledger_checks() {
    assert_leak_detected(Exit::Return);
}

#[test]
fn error_without_wake_consumption_trips_exit_and_ledger_checks() {
    assert_leak_detected(Exit::Error);
}
