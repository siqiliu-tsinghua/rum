use super::*;

#[path = "resources/handoff.rs"]
mod handoff;
#[path = "resources/panic.rs"]
mod panic;

#[test]
fn instruction_pause_and_guest_input_have_distinct_resume_channels() {
    let mut vm = session();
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
            for breakpoint in [false, true] {
                let mut s = delivery(breakpoint);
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
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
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
            let mut vm = session();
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
    let mut vm = session();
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

#[test]
fn cursor_frames_survive_instruction_steps_between_input_and_rebuild() {
    // Isolate a genuinely missing driver. The catalog has the same Sort
    // and Less handlers as the full installation, but no traversal driver.
    let mut bare = Session::new_suspension_vm();
    bare.bind_core_vm_builtins(|s| {
        for spec in rum_stdlib::docgen::installed_builtin_specs() {
            if matches!(spec.name, "Sort" | "Less") {
                s.register_builtin(spec);
            }
        }
    });
    let sort = "Sort[{2,1},Less]";
    assert!(matches!(
        bare.eval_request(sort).unwrap_err().error,
        SessionRequestError::Other { message } if message.contains("missing stdlib cursor driver")
    ));
    assert_eq!(
        session().eval_request(sort).unwrap().value,
        list(vec![int(1), int(2)])
    );
    for source in [
        r#"ReplaceAll[{1,2,3}, x_Integer:>(Print[x]; If[x==2,InputString["pause"]];x+1)]"#,
        r#"Table[If[i==2, InputString["pause"]]; i+j, {i,3}, {j,2}]"#,
        r#"Take[LazySelect[OddQ,LazyMap[Function[x,(If[x==2,InputString["pause"]];x)],LazyRange[]]],3]"#,
        r#"Sort[{3,1,2}, Function[{x,y},(Print[x];If[y==3,InputString["pause"]];x<y)]]"#,
        r#"Array[Function[i, (InputString["pause"]; i)], 3]"#,
        r#"StringIndent["x", ">", "BlankLines" :> (InputString["pause"]; True)]"#,
    ] {
        let mut vm = session();
        vm.enable_tracing(false);
        vm.vm_pause_handle().unwrap().request_pause();
        let mut at = vm.eval_request(source);
        let mut steps = 0;
        let mut prompts = 0;
        loop {
            match at {
                Err(ref fail)
                    if matches!(fail.error, SessionRequestError::InputRequired { .. }) =>
                {
                    let p = vm.pending_input_request().unwrap();
                    assert_eq!(p.prompt, "pause");
                    prompts += 1;
                    vm.vm_pause_handle().unwrap().request_pause();
                    at = vm.resume_eval_request_with_input("ok");
                }
                Err(ref wait) if wait.error == SessionRequestError::Paused => {
                    steps += 1;
                    assert!(steps < 1024);
                    at = vm.resume_paused_vm_request(true);
                }
                _ => break,
            }
        }
        assert!(prompts > 0, "{source}: {at:?}");
        assert!(steps > 1);
        let mut reference = session();
        reference.enable_tracing(false);
        for _ in 0..prompts {
            reference.queue_input_response("ok");
        }
        assert_eq!(at.unwrap(), reference.eval_request(source).unwrap());
        assert!(vm.pending_input_request().is_none());
    }
}

#[test]
fn resumed_native_pause_checks_cancel_and_the_original_deadline() {
    use rum_runtime::{EvalTerminationReason, kernel_api::ClosurePrintSink};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    for cancel in [true, false] {
        let mut s = session();
        let ticket = s.accept_cancellable_request().unwrap();
        let handle = ticket.cancel_handle();
        let (tx, rx) = mpsc::channel();
        s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
            move |line| tx.send(line.to_owned()).unwrap(),
        )));
        if !cancel {
            s.set_eval_timeout(Some(Duration::from_millis(200)));
        }
        s.eval_accepted_request(
            ticket,
            r#"tail=0; InputString["ready"]; Print["sleep"]; Pause[2]; tail=1"#,
        )
        .unwrap_err();
        assert_eq!(s.pending_input_request().unwrap().prompt, "ready");
        let control = std::thread::spawn(move || {
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), "sleep");
            std::thread::sleep(Duration::from_millis(20));
            let start = Instant::now();
            if cancel {
                handle.cancel();
            }
            start
        });
        let done = s.resume_eval_request_with_input("go").unwrap();
        let end = Instant::now();
        let latency = end.checked_duration_since(control.join().unwrap()).unwrap();
        let reason = if cancel {
            EvalTerminationReason::Cancelled
        } else {
            EvalTerminationReason::TimeConstraint
        };
        assert_eq!(done.termination, Some(reason));
        println!("resumed Pause[2] {reason:?} latency={latency:?}");
        assert!(latency < Duration::from_secs(1));
        s.clear_print_sink();
        s.set_eval_timeout(None);
        assert_eq!(s.eval_request("tail").unwrap().value, int(0));
    }
}
