use super::*;
use crate::runtime::debug_tools::resources::{MemoryOwner, vm_payload_bytes};
use crate::runtime::vm::bytecode::BodyBlock;

#[test]
fn rhs_watermarks_expire_between_turns_and_after_a_fault() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    s.eval_request("i=73; f[0]:=11").unwrap();
    s.iteration_product_budget.set((7, 99));
    for (tail, expected) in [
        (r#"Plus[1,"fault"]"#, Some(r#"{11,Plus[1,"fault"]}"#)),
        (r#"Plus[1,"fault",2]"#, Some(r#"{11,Plus[3,"fault"]}"#)),
        ("Plus[1,Slot[17]]", None),
    ] {
        let body = &format!(r#"If[i===1,f[0],(InputString["middle"];{tail})]"#);
        let mut m = machine(&mut s, &format!("Table[{body},{{i,2}}]"), body);
        let (blocks, defs) = m.program.watermark();
        assert!(matches!(
            m.run_until_input(&mut s),
            Err(EvalError::InputRequired { request }) if request.prompt == "middle"
        ));
        assert_eq!(
            m.program.watermark(),
            (blocks + 1, defs),
            "each turn releases its RHS and definition"
        );
        m.values.push(s.resume_suspended_evaluation("ok").unwrap());
        let result = m.run_until_input(&mut s);
        if let Some(expected) = expected {
            assert_eq!(result.unwrap(), s.lower_text(expected).unwrap());
        } else {
            assert!(
                matches!(result, Err(EvalError::VmError(msg)) if msg.contains("unbound function slot"))
            );
        }
        assert_eq!(
            m.program.watermark(),
            (blocks, defs),
            "completion and VM fault both release the body"
        );
        assert_eq!(s.iteration_product_budget.get(), (7, 99));
        assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(73));
    }
}

#[test]
fn partial_body_emission_rolls_back_with_the_binding_already_armed() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    s.eval_request("i=73").unwrap();
    s.iteration_product_budget.set((7, 99));
    let body = "Plus[Map[Function[x,x],{1}],Slot[17]]";
    let mut m = machine(&mut s, &format!("Table[{body},{{i,2}}]"), body);
    let mark = m.program.watermark();
    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::VmError(msg)) if msg.contains("unbound function slot"))
    );
    assert_eq!(
        m.program.watermark(),
        mark,
        "discard partially emitted callback"
    );
    assert_eq!(s.iteration_product_budget.get(), (7, 99));
    assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(73));
}

#[test]
fn stepped_input_resumes_after_effects_and_sees_host_mutation() {
    let mut s = session();
    s.install_system_own_value("IteratorHostValue", Expr::small_integer(2));
    s.eval_request("i=73; n=0").unwrap();
    s.iteration_product_budget.set((7, 99));
    let source = r#"Table[(n=10*n+i; InputString[i]; {n,System`IteratorHostValue}),{i,2}]"#;
    s.vm_pause_handle().unwrap().request_pause();
    let mut result = s.eval_request(source);
    let mut prompts = Vec::new();
    let mut steps = 0;
    for _ in 0..300 {
        let Err(wait) = &result else { break };
        match &wait.error {
            SessionRequestError::Paused => {
                steps += 1;
                result = s.resume_paused_vm_request(true);
            }
            SessionRequestError::InputRequired { request } => {
                prompts.push(request.prompt.clone());
                assert!(prompts.len() <= 2, "body replayed input: {prompts:?}");
                s.install_system_own_value(
                    "IteratorHostValue",
                    Expr::small_integer(7 + prompts.len() as i64),
                );
                s.vm_pause_handle().unwrap().request_pause();
                result = s.resume_eval_request_with_input("ok");
            }
            error => panic!("unexpected wake {error:?}"),
        }
    }
    assert_eq!(prompts, ["1", "2"]);
    assert!(steps > 2);
    assert_eq!(
        result.unwrap().value,
        s.lower_text("{{1,8},{12,9}}").unwrap()
    );
    assert_eq!(s.iteration_product_budget.get(), (7, 99));
    assert_eq!(
        s.eval_request("{n,i}").unwrap().value,
        s.lower_text("{12,73}").unwrap()
    );
}

#[test]
fn valueq_retires_the_inner_owner_and_preserves_the_outer_turn() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    s.eval_request("i=73; j=71; f[0]:=11").unwrap();
    s.iteration_product_budget.set((7, 99));
    let body = r#"{ValueQ[Table[(f[0];InputString["discard"]),{j,2}]],InputString[i],i,j}"#;
    let mut m = machine(&mut s, &format!("Table[{body},{{i,2}}]"), body);
    let mark = m.program.watermark();
    for i in ["1", "2"] {
        assert!(
            matches!(m.run_until_input(&mut s), Err(EvalError::InputRequired{request}) if request.prompt == i)
        );
        assert_eq!(
            m.program.watermark(),
            (mark.0 + 1, mark.1),
            "retirement boundary at outer input"
        );
        m.values.push(s.resume_suspended_evaluation(i).unwrap());
    }
    assert_eq!(
        m.run_until_input(&mut s).unwrap(),
        s.lower_text(r#"{{True,"1",1,71},{True,"2",2,71}}"#)
            .unwrap()
    );
    assert_eq!(m.program.watermark(), mark);
    assert_eq!(counts(&m), (1, 2));
    assert_eq!(s.iteration_product_budget.get(), (7, 99));
    assert_eq!(
        s.eval_request("{i,j}").unwrap().value,
        s.lower_text("{73,71}").unwrap()
    );
}

#[test]
fn limit_armed_in_the_body_charges_the_retained_handle() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let body = r#"MemoryConstrained[InputString[i],100000000]"#;
    let mut m = machine(&mut s, &format!("Table[{body},{{i,2}}]"), body);
    let mark = m.program.watermark();
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::InputRequired { .. })
    ));
    assert_eq!(s.active_memory_limit(), Some(100000000));
    let iter = m
        .frames
        .iter_mut()
        .find_map(|frame| match frame {
            Frame::Scope(scope) => scope.iterator_mut(),
            _ => None,
        })
        .unwrap();
    let charged = vm_payload_bytes(|v| iter.visit_capacity(v));
    let owner = iter
        .block
        .take()
        .expect("acquired before MemoryConstrained");
    let bare = vm_payload_bytes(|v| iter.visit_capacity(v));
    assert_eq!(
        charged - bare,
        size_of::<BodyBlock>(),
        "retained handle capacity"
    );
    iter.block = Some(owner);
    m.values.push(s.resume_suspended_evaluation("one").unwrap());
    s.queue_input_response("two");
    assert_eq!(
        m.run_until_input(&mut s).unwrap(),
        s.lower_text(r#"{"one","two"}"#).unwrap()
    );
    assert_eq!(m.program.watermark(), mark);
}

#[test]
fn accounting_transfers_from_live_body_to_park_and_releases_on_wake_or_cancel() {
    for cancel in [false, true] {
        let mut s = session();
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "Echo",
            "",
            |s, _, args| {
                if args.is_empty() && s.current_memory_limit.is_none() {
                    s.current_memory_limit = Some(usize::MAX);
                    s.note_accounting_arm();
                } else {
                    assert!(s.engine.active_bytes() > size_of::<Machine>());
                    s.assert_maintained_memory_accounting();
                }
                Ok(system_expr("Null"))
            },
            MemoryGrowthContract::NonAmplifying,
        ));
        s.eval_request("i=73").unwrap();
        s.iteration_product_budget.set((7, 99));
        let wait = s
            .eval_request("Table[(Echo[];Echo[i];InputString[i];Echo[i];i),{i,2}]")
            .unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("1")
            }
        );
        s.assert_maintained_memory_accounting();
        assert_eq!(s.engine.active_bytes(), 0);
        assert!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension) > size_of::<BodyBlock>()
        );
        if cancel {
            s.request_cancel_handle().cancel();
            let done = s
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        } else {
            s.queue_input_response("two");
            assert_eq!(
                s.resume_eval_request_with_input("one").unwrap().value,
                s.lower_text("{1,2}").unwrap()
            );
        }
        s.assert_maintained_memory_accounting();
        for owner in [
            MemoryOwner::PendingSuspension,
            MemoryOwner::ResumingSuspension,
        ] {
            assert_eq!(s.walked_memory_owner_bytes(owner), 0);
        }
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(s.iteration_product_budget.get(), (7, 99));
        assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(73));
    }
}
