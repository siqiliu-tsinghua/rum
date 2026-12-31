use super::*;
use crate::runtime::debug_tools::resources::{MemoryOwner, occurrence::session_breakdown};
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::machine::probe::with_turn_observer;
use crate::runtime::{EvalTerminationReason, RuntimeInputRequest, SessionRequestError};
use rum_core::Expr;
use std::cell::Cell;
use std::rc::Rc;

const READ: &str = r#"{41,InputString["amount"],InputString["again"]}"#;

fn armed() -> Session {
    let mut s = Session::new_suspension_vm();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    s
}

fn spare(m: &mut Machine) -> usize {
    let old = m.values.capacity();
    m.values.reserve_exact(131);
    let operands = (m.values.capacity() - old) * size_of::<Expr>();
    let block = &mut m.program.blocks[m.program.entry];
    let old = block.code.capacity();
    block.code.reserve_exact(77);
    let code = (block.code.capacity() - old) * size_of::<Instruction>();
    assert!(code > 0 && operands > 0);
    operands + code
}

#[test]
fn code_and_operand_capacity_cross_the_live_limit_by_one_byte() {
    let _entry = NativeStackEntry::enter();
    let mut s = armed();
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    let source = s.lower_text(READ).unwrap();
    let mut m = Machine::new(&s, source).unwrap();
    // Reserve enough for the first operand on both paths.
    m.values.reserve(4);
    m.charge_active(&mut s, 0).unwrap();
    let active = s.engine.active_bytes();
    let before = session_breakdown(&s).total().ceiling_bytes();
    let added = spare(&mut m);
    let limit = before + added - 1;
    s.current_memory_limit = Some(limit);
    assert!(
        matches!(m.charge_active(&mut s, 0), Err(EvalError::MemoryConstraintExceeded {limit: actual}) if actual==limit)
    );
    assert_eq!(s.engine.active_bytes(), active + added);
    s.assert_maintained_memory_accounting();
    s.current_memory_limit = Some(limit + 1);
    m.charge_active(&mut s, 0).unwrap();
    println!(
        "armed active={active} spare={added} refused={limit} admitted={}",
        limit + 1
    );
}

#[test]
fn same_spare_bytes_follow_two_input_generations_then_release() {
    for cancel in [false, true] {
        let mut baseline = [0; 2];
        for reserve in [false, true] {
            let mut s = armed();
            let delta = Rc::new(Cell::new(0));
            let observed = delta.clone();
            let mut result = with_turn_observer(
                Box::new(move |m, _| {
                    if reserve && observed.get() == 0 {
                        m.values.reserve(4);
                        observed.set(spare(m));
                    }
                    Ok(())
                }),
                || s.eval_request(READ),
            );
            let mut generation = None;
            for (i, prompt) in ["amount", "again"].into_iter().enumerate() {
                assert_eq!(
                    result.as_ref().unwrap_err().error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new(prompt)
                    }
                );
                assert_ne!(s.pending_suspension_generation(), generation);
                generation = s.pending_suspension_generation();
                assert_eq!(s.engine.active_bytes(), 0);
                s.assert_maintained_memory_accounting();
                let pending = session_breakdown(&s)
                    .field("pending_suspension")
                    .ceiling_bytes();
                if reserve {
                    assert!(delta.get() > 0);
                    assert_eq!(pending, baseline[i] + delta.get());
                } else {
                    baseline[i] = pending;
                }
                let shadow = s.accounting_shadow().unwrap().snapshot();
                assert_eq!(shadow.live, 0);
                assert_eq!(shadow.pushes, shadow.pops);
                println!(
                    "parked {prompt} cancel={cancel} bytes={pending} delta={}",
                    delta.get()
                );
                if i == 0 {
                    result = s.resume_eval_request_with_input("one");
                }
            }
            if cancel {
                s.request_cancel_handle().cancel();
                let value = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                assert_eq!(value.termination, Some(EvalTerminationReason::Cancelled));
            } else {
                assert_eq!(
                    s.resume_eval_request_with_input("two")
                        .unwrap()
                        .value
                        .to_string(),
                    r#"List[41, "one", "two"]"#
                );
            }
            assert_eq!(s.engine.active_bytes(), 0);
            assert_eq!(
                s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
                0
            );
            assert_eq!(
                s.walked_memory_owner_bytes(MemoryOwner::ResumingSuspension),
                0
            );
            s.assert_maintained_memory_accounting();
        }
    }
}

#[test]
fn wake_rechecks_physical_and_logical_limits_before_the_suffix() {
    use crate::runtime::native_stack_guard::with_thread_native_stack_base;
    for expected in [
        None,
        Some(EvalTerminationReason::StackLimit),
        Some(EvalTerminationReason::RecursionLimit),
    ] {
        let mut s = Session::new_suspension_vm();
        s.eval_request(r#"{11,InputString["same"],InputString["tail"]}"#)
            .unwrap_err();
        assert_eq!(s.pending_input_request().unwrap().prompt, "same");
        s.queue_input_response("reserved");
        let outcome = match expected {
            Some(EvalTerminationReason::StackLimit) => {
                // Simulate an exhausted physical stack at a shallow guest level.
                with_thread_native_stack_base(usize::MAX, || {
                    s.resume_eval_request_with_input("answer")
                })
            }
            Some(EvalTerminationReason::RecursionLimit) => {
                s.set_recursion_limit(1);
                s.resume_eval_request_with_input("answer")
            }
            _ => s.resume_eval_request_with_input("answer"),
        }
        .unwrap();
        assert_eq!(outcome.termination, expected);
        s.set_recursion_limit(256);
        if expected.is_none() {
            assert_eq!(
                outcome.value.to_string(),
                r#"List[11, "answer", "reserved"]"#
            );
        } else {
            assert_eq!(
                s.eval_request("InputString[]").unwrap().value,
                Expr::string("reserved")
            );
        }
        assert!(s.pending_input_request().is_none());
        println!("wake limit={expected:?} consumed={}", expected.is_none());
    }
}

#[test]
fn active_memory_observation_counts_code_spare_without_arming() {
    for (observe, scan) in [
        ("MemoryInUse[]", false),
        ("MaxMemoryUsed[]", false),
        ("MemoryInUse[]", true),
        ("MaxMemoryUsed[]", true),
    ] {
        for arm in [false, true] {
            let mut baseline = 0;
            for reserve in [false, true] {
                let mut s = Session::new_suspension_vm();
                if scan {
                    // Install before arming, so the earlier assignment cannot
                    // supply the high-water mark being measured here.
                    s.eval_text("tag /: Plus[tag,1] := 7").unwrap();
                    assert!(s.has_up_value_definitions);
                }
                s.resource_limits.eval_memory_limit = arm.then_some(usize::MAX);
                let delta = Rc::new(Cell::new(0));
                let observed = delta.clone();
                let value = with_turn_observer(
                    Box::new(move |m, _| {
                        if reserve && observed.get() == 0 {
                            let block = &mut m.program.blocks[m.program.entry];
                            let before = block.code.capacity();
                            block.code.reserve_exact(4096);
                            observed
                                .set((block.code.capacity() - before) * size_of::<Instruction>());
                        }
                        Ok(())
                    }),
                    || s.eval_request(observe),
                )
                .unwrap()
                .value
                .to_string()
                .parse::<usize>()
                .unwrap();
                assert_eq!(s.accounting_shadow().is_some(), arm);
                assert_eq!(s.engine.active_bytes(), 0);
                if !reserve {
                    baseline = value;
                } else {
                    println!(
                        "{observe} scan={scan} armed={arm} baseline={baseline} delta={} result={value}",
                        delta.get()
                    );
                    assert!(delta.get() > 0);
                    assert_eq!(value, baseline + delta.get());
                }
            }
        }
    }
}

#[path = "retained.rs"]
mod retained;

#[path = "wake_stack.rs"]
mod wake_stack;

mod same_test;
