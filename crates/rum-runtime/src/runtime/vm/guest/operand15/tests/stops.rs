use super::*;
thread_local! { pub(super) static POLLS: Cell<usize> = const { Cell::new(0) }; }
#[test]
fn checked_operand_polls_bracket_the_instruction_batch() {
    let _entry = NativeStackEntry::enter();
    for up in [false, true] {
        let mut s = session();
        calibrate(&mut s);
        if up {
            s.eval_request("tag /: upHead[tag,1]:=7").unwrap();
        }
        assert_eq!(s.has_up_value_definitions, up);
        for width in [1023, 1024, 1025] {
            let expr = operand(width);
            for compiled in [true, false] {
                let mut m = empty_machine(&s);
                POLLS.set(0);
                POLL_HOOK.set(Some(|_| POLLS.set(POLLS.get() + 1)));
                if compiled {
                    m.push_expression_compiled(&mut s, expr.clone(), false)
                        .unwrap();
                } else {
                    m.push_expression(&mut s, expr.clone(), false).unwrap();
                    assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
                }
                let result = m.run_until_input(&mut s);
                POLL_HOOK.set(None);
                assert_eq!(result.unwrap(), expr);
                let count = POLLS.get();
                eprintln!("operand width={width} upvalue={up} compiled={compiled} polls={count}");
                assert_eq!(count, 3 + (width - 1) / 1024 + 2 * usize::from(up));
            }
        }
    }
}

#[test]
fn first_middle_and_last_poll_cancel_the_live_and_parked_cleanup_in_order() {
    use crate::runtime::vm::machine::probe::with_turn_observer;
    use crate::runtime::{EvalTerminationReason, SessionRequestError};
    thread_local! { static REMAINING: Cell<usize> = const { Cell::new(0) }; }

    let _entry = NativeStackEntry::enter();
    let args = (1..=1025)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let expr = format!("gMicroWideMatcher[{args}]");
    let source = format!(
        r#"WithCleanup[WithCleanup[(MatchQ[{expr},{expr}];InputString["park"]),journal=10*journal+1],journal=10*journal+2]"#
    );
    for inject in [1, 3, 6, 0] {
        let mut reference = None;
        for ordinary in [true, false] {
            let mut s = session();
            calibrate(&mut s);
            let _handle = ordinary.then(|| s.vm_pause_handle().unwrap());
            s.eval_request("journal=0; tag /: upHead[tag,1]:=7")
                .unwrap();
            let _ticket = s.request_cancel_handle();
            let target = s.lower_text(&expr).unwrap();
            let seen = std::rc::Rc::new(Cell::new(false));
            let count = seen.clone();
            let done = with_turn_observer(
                Box::new(move |m, _| {
                    if !count.get() {
                        let compact = match m.frames.last() {
                            Some(Frame::Literal(Some(value))) if value == &target => Some(true),
                            Some(Frame::Code(c))
                                if c.pc == 0
                                    && m.program.blocks[c.block].root.as_ref() == Some(&target) =>
                            {
                                Some(false)
                            }
                            _ => None,
                        };
                        if let Some(compact) = compact {
                            assert_eq!(compact, !ordinary);
                            count.set(true);
                            REMAINING.set(inject);
                            POLL_HOOK.set(Some(|s| {
                                let n = REMAINING.get();
                                if n > 0 {
                                    REMAINING.set(n - 1);
                                }
                                if n == 1 {
                                    assert!(s.interrupt_armed);
                                    s.request_cancel_handle().cancel();
                                }
                            }));
                        }
                    }
                    Ok(())
                }),
                || s.eval_request(&source),
            );
            POLL_HOOK.set(None);
            assert!(seen.get());
            assert_eq!(REMAINING.get(), 0);
            let response = if inject == 0 {
                assert!(
                    matches!(done.unwrap_err().error,SessionRequestError::InputRequired{request} if request.prompt=="park")
                );
                s.request_cancel_handle().cancel();
                s.finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap()
            } else {
                done.unwrap()
            };
            assert_eq!(response.termination, Some(EvalTerminationReason::Cancelled));
            let next = s.eval_request("{journal,1+1}").unwrap();
            let expected = if inject == 0 { "{12,2}" } else { "{0,2}" };
            assert_eq!(next.value, s.lower_text(expected).unwrap());
            if ordinary {
                reference = Some((response, next));
            } else {
                assert_eq!(Some((response, next)), reference);
            }
        }
    }
}
