use super::*;
use crate::runtime::debug_tools::resources::vm_payload_bytes;
use crate::runtime::vm::resources::ParkedMachine;

#[test]
fn late_debugger_and_meter_see_the_original_pc_prefix_and_parked_roots() {
    let _entry = NativeStackEntry::enter();
    for step in [false, true] {
        let mut reference = None;
        for ordinary in [true, false] {
            let mut s = session();
            calibrate(&mut s);
            let mut m = empty_machine(&s);
            let input = operand(4);
            m.values.push(Expr::string("prefix"));
            if ordinary {
                m.push_expression_compiled(&mut s, input.clone(), false)
                    .unwrap();
            } else {
                m.push_expression(&mut s, input.clone(), false).unwrap();
                assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
            }
            s.current_memory_limit = Some(usize::MAX);
            s.note_accounting_arm();
            if step {
                s.engine.resume_step(true);
            } else {
                s.vm_pause_handle().unwrap().request_pause();
            }
            assert!(matches!(
                m.run_until_input(&mut s),
                Err(EvalError::VmPaused)
            ));
            let Some(Frame::Code(code)) = m.frames.last() else {
                panic!("debugger parked outside the ordinary operand block");
            };
            let block = &m.program.blocks[code.block];
            let pc = usize::from(step);
            assert_eq!(code.pc, pc);
            assert_eq!(block.root.as_ref(), Some(&input));
            assert_eq!(m.values.len(), 1 + pc);
            let position = (
                code.dispatch_position(),
                code.catch_return,
                code.base,
                m.values.clone(),
            );
            let mut parked = ParkedMachine(m);
            let bytes = vm_payload_bytes(|v| parked.trace_roots(v));
            let observation = (position, bytes, s.peak_memory_proxy_bytes.get());
            if ordinary {
                reference = Some(observation);
            } else {
                assert_eq!(Some(observation), reference, "step={step}");
            }
            s.assert_maintained_memory_accounting();
            s.engine.resume_step(false);
            assert_eq!(parked.0.run_until_input(&mut s).unwrap(), input);
            assert_eq!(s.eval_request("19").unwrap().value, Expr::small_integer(19));
        }
    }
}

#[test]
fn an_occupied_matching_cycle_key_takes_the_real_definition_scan() {
    let _entry = NativeStackEntry::enter();
    for width in [1, 4] {
        for ordinary in [true, false] {
            let mut s = session();
            calibrate(&mut s);
            s.eval_request("tag /: test[tag,1] := 7").unwrap();
            let input = operand(width);
            let mut m = empty_machine(&s);
            m.active_evaluations
                .enter(0, s.evaluation_epoch, input.clone())
                .unwrap();
            assert!(!m.active_evaluations.is_empty());
            if ordinary {
                m.push_expression_compiled(&mut s, input.clone(), false)
                    .unwrap();
            } else {
                m.push_expression(&mut s, input.clone(), false).unwrap();
                assert!(matches!(m.frames.last(), Some(Frame::Literal(Some(_)))));
            }
            assert!(
                matches!(m.run_until_input(&mut s), Err(EvalError::EvaluationCycleDetected { expr }) if expr == input.to_string())
            );
            assert_eq!(s.eval_request("23").unwrap().value, Expr::small_integer(23));
        }
    }
}
