use super::*;

#[test]
fn instruction_pause_and_guest_input_have_distinct_resume_channels() {
    let mut vm = session(true);
    let handle = vm.vm_pause_handle().unwrap();
    handle.request_pause();
    let stop = vm
        .eval_request(r#"InputString["one"]; InputString["two"]"#)
        .unwrap_err();
    assert_eq!(stop.error, SessionRequestError::Paused);
    assert!(vm.pending_input_request().is_none());
    assert!(vm.resume_eval_request_with_input("wrong channel").is_err());
    let input = vm.resume_paused_vm_request(false).unwrap_err();
    assert_eq!(
        input.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("one")
        }
    );
    assert!(vm.resume_paused_vm_request(true).is_err());
    handle.request_pause();
    assert_eq!(
        vm.resume_eval_request_with_input("a").unwrap_err().error,
        SessionRequestError::Paused
    );
    vm.queue_input_response("saved");
    let done = vm.resume_paused_vm_request(false).unwrap();
    assert_eq!(done.value, text("saved"));
    assert_eq!(
        done,
        run(
            r#"InputString["one"]; InputString["two"]"#,
            &[("one", "a"), ("two", "saved")],
            false,
            true
        )
        .0
    );
}

#[test]
fn deep_guest_calls_match_walker_stack_termination_at_host_budgets() {
    for limit in [262144, 1048576] {
        for (depth, exhausted) in [(2, false), (2048, true)] {
            let mut runs = Vec::new();
            for vm in [false, true] {
                let mut s = session(vm);
                s.enable_tracing(false);
                s.set_native_stack_limit(limit);
                s.queue_input_response("ok");
                let source = format!(
                    r#"f[0] := InputString["bottom"]; f[n_] := (f[Plus[n,-1]]; n); f[{depth}]"#
                );
                let done = s.eval_request(&source).unwrap();
                if exhausted {
                    assert_eq!(
                        done.termination,
                        Some(rum_runtime::EvalTerminationReason::StackLimit)
                    );
                    assert!(
                        done.messages
                            .iter()
                            .any(|m| m.symbol == "General" && m.tag == "reslim")
                    );
                } else {
                    assert_eq!(done.value, int(depth));
                    assert!(done.termination.is_none());
                }
                runs.push(done);
            }
            assert_eq!(runs[0], runs[1]);
        }
    }
    // A low logical limit wins independently of the much larger byte budget.
    for vm in [false, true] {
        let mut s = session(vm);
        s.set_recursion_limit(8);
        assert_eq!(
            s.eval_request("f[n_] := (f[n+1]; n); f[0]")
                .unwrap()
                .termination,
            Some(rum_runtime::EvalTerminationReason::RecursionLimit)
        );
    }
}

#[test]
fn deadline_and_cancel_across_wait_precede_queued_input() {
    use std::time::Duration;
    for cancel in [false, true] {
        for input_wait in [false, true] {
            let mut vm = session(true);
            if !cancel {
                vm.set_eval_timeout(Some(Duration::from_millis(50)));
            }
            let handle = vm.request_cancel_handle();
            if !input_wait {
                vm.vm_pause_handle().unwrap().request_pause();
            }
            let wait = vm
                .eval_request("InputString[1]; InputString[2]")
                .unwrap_err();
            match (input_wait, wait.error) {
                (true, SessionRequestError::InputRequired { request }) => {
                    assert_eq!(request.prompt, "1")
                }
                (false, SessionRequestError::Paused) => (),
                pair => panic!("unexpected suspension {pair:?}"),
            }
            vm.queue_input_response("saved");
            if cancel {
                handle.cancel();
            } else {
                std::thread::sleep(Duration::from_millis(65));
            }
            let done = if input_wait {
                vm.resume_eval_request_with_input("discard")
            } else {
                vm.resume_paused_vm_request(false)
            }
            .unwrap();
            assert_eq!(
                done.termination,
                Some(if cancel {
                    rum_runtime::EvalTerminationReason::Cancelled
                } else {
                    rum_runtime::EvalTerminationReason::TimeConstraint
                })
            );
            vm.set_eval_timeout(None);
            assert_eq!(
                vm.eval_request("InputString[]").unwrap().value,
                text("saved")
            );
        }
    }
}

#[test]
fn stepping_through_a_computed_definition_keeps_its_single_vm_owner() {
    let source = r#"f[InputString[1]] := 7; f["key"]"#;
    let expected = run(source, &[("1", "key")], true, true).0;
    let mut vm = session(true);
    vm.queue_input_response("key");
    vm.vm_pause_handle().unwrap().request_pause();
    let mut result = vm.eval_request(source);
    let mut steps = 0;
    while matches!(&result, Err(wait) if wait.error == SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 64);
        result = vm.resume_paused_vm_request(true);
    }
    assert!(steps >= 4);
    let mut done = result.unwrap();
    align_trace(&mut done.trace);
    assert_eq!(done, expected);
}
