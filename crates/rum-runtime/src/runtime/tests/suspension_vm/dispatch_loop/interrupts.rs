use super::*;

#[test]
fn host_interrupt_at_an_inner_pc_wins_at_the_cap_and_before_cold_work() {
    thread_local! { static LAST: Cell<Option<(usize, usize)>> = const { Cell::new(None) }; }
    fn expire(s: &mut Session, pc: usize, offset: usize, _: &Instruction) {
        LAST.set(Some((pc, offset)));
        if pc == 17 {
            assert_eq!(offset, 17, "interrupt must arrive inside a consecutive run");
            s.eval_deadline = Some(Instant::now());
        }
    }
    fn both(s: &mut Session, pc: usize, offset: usize, op: &Instruction) {
        expire(s, pc, offset, op);
        if pc == 17 {
            s.request_cancel_handle().cancel();
        }
    }
    let _entry = NativeStackEntry::enter();
    for cancel in [false, true] {
        for length in [80, 1600] {
            let mut s = vm_session();
            let accepted = s.accept_cancellable_request().unwrap();
            s.install_accepted_request(accepted).unwrap();
            s.begin_top_level_interrupt_budget();
            s.queue_input_response("unused");
            let mut code = Vec::new();
            for _ in 0..length / 2 {
                code.extend([
                    Instruction::Push(Expr::small_integer(1)),
                    Instruction::Discard,
                ]);
            }
            // A cold error exposes a missing poll before the handler itself.
            code.push(Instruction::Reject("cold opcode executed".into()));
            let mut m = bare(&s, code);
            let probe = Probe::install(if cancel { both } else { expire });
            let err = m.run_until_input(&mut s).unwrap_err();
            drop(probe);
            assert!(
                matches!(
                    (cancel, &err),
                    (true, EvalError::Cancelled) | (false, EvalError::TimeConstraintExceeded)
                ),
                "{err:?}"
            );
            let last = length.min(1024) - 1;
            assert_eq!(
                LAST.take(),
                Some((last, last)),
                "last issued simple instruction"
            );
            s.take_active_accepted_request().unwrap().finish();
            assert_eq!(
                s.eval_request("InputString[]").unwrap().value,
                Expr::string("unused")
            );
        }
    }
}

#[test]
fn wake_interrupt_precedes_stepping_and_preserves_the_next_input_reply() {
    for cancel in [false, true] {
        for input in [false, true] {
            let mut s = vm_session();
            let handle = s.request_cancel_handle();
            if !input {
                s.vm_pause_handle().unwrap().request_pause();
            }
            let wait = s
                .eval_request(r#"1;2;InputString["wake"];InputString[]"#)
                .unwrap_err();
            match (input, wait.error) {
                (true, SessionRequestError::InputRequired { request }) => {
                    assert_eq!(request.prompt, "wake")
                }
                (false, SessionRequestError::Paused) => (),
                other => panic!("unexpected wait {other:?}"),
            }
            s.queue_input_response("saved");
            s.eval_deadline = Some(Instant::now());
            if cancel {
                handle.cancel();
            }
            let done = if input {
                s.resume_eval_request_with_input("discard")
            } else {
                s.resume_paused_vm_request(true)
            }
            .unwrap();
            assert_eq!(
                done.termination,
                Some(if cancel {
                    EvalTerminationReason::Cancelled
                } else {
                    EvalTerminationReason::TimeConstraint
                })
            );
            assert_eq!(
                s.eval_request("InputString[]").unwrap().value,
                Expr::string("saved")
            );
        }
    }
}

#[test]
fn interrupt_at_an_inner_pause_or_operand_fault_wins_and_leaves_the_trigger_armed() {
    let _entry = NativeStackEntry::enter();
    for request_pause in [true, false] {
        let mut s = vm_session();
        let accepted = s.accept_cancellable_request().unwrap();
        s.install_accepted_request(accepted).unwrap();
        s.begin_top_level_interrupt_budget();
        s.queue_input_response("unused");
        let interrupt: AfterSimple = if request_pause {
            |s, _, offset, _| {
                if offset == 1 {
                    s.request_cancel_handle().cancel();
                    s.vm_pause_handle().unwrap().request_pause();
                }
            }
        } else {
            |s, _, offset, _| {
                if offset == 1 {
                    s.request_cancel_handle().cancel();
                }
            }
        };
        let probe = Probe::install(interrupt);
        let mut m = bare(
            &s,
            vec![
                Instruction::Push(Expr::small_integer(1)),
                Instruction::Discard,
                Instruction::Local(0),
            ],
        );
        let result = m.run_until_input(&mut s);
        drop(probe);
        assert!(
            matches!(result, Err(EvalError::Cancelled)),
            "inner exit: {result:?}"
        );
        s.take_active_accepted_request().unwrap().finish();
        let result = s.eval_request("InputString[]");
        let done = if request_pause {
            assert_eq!(result.unwrap_err().error, SessionRequestError::Paused);
            s.resume_paused_vm_request(false).unwrap()
        } else {
            result.unwrap()
        };
        assert_eq!(done.value, Expr::string("unused"));
    }
}

#[test]
fn backward_jumps_spend_the_same_run_budget() {
    thread_local! { static ISSUED: Cell<usize> = const { Cell::new(0) }; }
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let request = s.accept_cancellable_request().unwrap();
    s.install_accepted_request(request).unwrap();
    s.begin_top_level_interrupt_budget();
    let _probe = Probe::install(|s, pc, offset, _| {
        assert_eq!(pc, 0);
        let issued = ISSUED.get();
        assert_eq!(issued, offset);
        assert!(issued < 1024);
        ISSUED.set(issued + 1);
        if issued == 17 {
            s.request_cancel_handle().cancel();
        }
    });
    let mut m = bare(&s, vec![Instruction::Jump(0)]);
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::Cancelled)
    ));
    assert_eq!(ISSUED.take(), 1024);
    s.take_active_accepted_request().unwrap().finish();
}

#[test]
fn step_armed_between_simple_instructions_spends_one_issue_on_the_checked_turn() {
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let mut m = bare(
        &s,
        vec![
            Instruction::Push(Expr::small_integer(1)),
            Instruction::Discard,
            Instruction::Push(Expr::small_integer(2)),
        ],
    );
    let _probe = Probe::install(|s, pc, _, _| {
        if pc == 0 {
            s.engine.resume_step(true);
        }
    });
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::VmPaused)
    ));
    let Some(Frame::Code(code)) = m.frames.last() else {
        panic!("missing paused frame")
    };
    assert_eq!(code.dispatch_position(), (0, 2, 1, 0));
    assert!(m.values.is_empty());
    s.engine.resume_step(false);
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(2));
}
