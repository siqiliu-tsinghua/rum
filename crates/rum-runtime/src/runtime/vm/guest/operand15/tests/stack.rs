use super::*;
use crate::runtime::SessionRequestError;
use crate::runtime::vm::machine::probe::with_turn_observer;
use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn a_new_upvalue_at_issue_cannot_skip_the_scan_frame_limit() {
    let _entry = NativeStackEntry::enter();
    for ordinary in [true, false] {
        let mut s = session();
        calibrate(&mut s);
        let mut m = empty_machine(&s);
        m.push_frame(Frame::Literal(None));
        m.push_frame(Frame::Literal(None));
        if ordinary {
            m.push_expression_compiled(&mut s, operand(4), false)
                .unwrap();
        } else {
            m.push_expression(&mut s, operand(4), false).unwrap();
            assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
        }
        s.eval_request("tag /: test[tag,1] := 7").unwrap();
        s.set_recursion_limit(3);
        assert!(matches!(
            m.run_until_input(&mut s),
            Err(EvalError::RecursionLimitExceeded { limit: 3 })
        ));
    }
}

#[test]
fn only_a_complete_ordinary_integer_emission_trains_the_physical_check() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut refused = false;
    let mut deferred = false;
    let mut trained = false;
    for limit in (128..256 << 10).step_by(128) {
        let mut m = empty_machine(&s);
        s.set_native_stack_limit(limit);
        EMITTER_HEADROOM.set(None);
        match m.push_expression(&mut s, operand(4), false) {
            Err(EvalError::StackLimitExceeded { .. }) => refused = true,
            Ok(()) => {
                let Some(Frame::Code(code)) = m.frames.last() else {
                    panic!("an untrained operand skipped the emitter");
                };
                if m.program.blocks[code.block]
                    .iter()
                    .any(|i| matches!(i, Instruction::EvaluateHeld(..)))
                {
                    deferred = true;
                } else {
                    assert!(EMITTER_HEADROOM.get().is_some());
                    trained = true;
                    break;
                }
            }
            Err(other) => panic!("{other:?}"),
        }
        assert_eq!(
            EMITTER_HEADROOM.get(),
            None,
            "failed emission trained at {limit}"
        );
        s.set_native_stack_limit(2 << 20);
    }
    assert!(
        refused && deferred && trained,
        "root={refused} child={deferred} success={trained}"
    );
}

fn watch_entries<T>(run: impl FnOnce() -> T) -> (Vec<bool>, T) {
    let entries = Rc::new(RefCell::new(Vec::new()));
    let result = with_turn_observer(
        Box::new({
            let entries = entries.clone();
            let target = operand(4);
            move |m, _| {
                match m.frames.last() {
                    Some(Frame::Literal(Some(e))) if e == &target => {
                        entries.borrow_mut().push(true)
                    }
                    Some(Frame::Code(c))
                        if c.pc == 0
                            && m.program.blocks[c.block].root.as_ref() == Some(&target) =>
                    {
                        entries.borrow_mut().push(false);
                    }
                    _ => (),
                }
                Ok(())
            }
        }),
        run,
    );
    (Rc::into_inner(entries).unwrap().into_inner(), result)
}

#[test]
fn a_parked_request_retrains_after_moving_to_a_smaller_thread() {
    let large = std::thread::Builder::new().stack_size(8 << 20).spawn(|| {
        let _entry = NativeStackEntry::enter();
        let mut s = session();
        calibrate(&mut s);
        let x = operand(4);
        let source = format!(r#"MatchQ[{x},{x}]; InputString["move"]; MatchQ[{x},{x}]; MatchQ[{x},{x}]"#);
        let (entries, result) = watch_entries(|| s.eval_request(&source));
        assert!(matches!(result.unwrap_err().error, SessionRequestError::InputRequired { request } if request.prompt == "move"));
        assert_eq!(entries, [true, true]);
        s
    }).unwrap();
    let mut s = large.join().unwrap();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            assert_eq!(EMITTER_HEADROOM.get(), None);
            s.set_native_stack_limit(1 << 20);
            let (entries, result) = watch_entries(|| s.resume_eval_request_with_input("ok"));
            assert_eq!(result.unwrap().value, system_expr("True"));
            assert_eq!(entries.first(), Some(&false));
            assert!(entries[1..].contains(&true), "{entries:?}");
            assert_eq!(s.eval_request("17").unwrap().value, Expr::small_integer(17));
        })
        .unwrap()
        .join()
        .unwrap();
}
