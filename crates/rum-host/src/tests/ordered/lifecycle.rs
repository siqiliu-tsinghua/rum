use super::*;
use std::sync::{Arc, Mutex};

#[test]
fn ordered_vm_every_step_and_input_are_cumulative() {
    let mut vm = HostSession::builder().build_suspension_vm();
    vm.pause_handle().request_pause();
    let mut r = vm.eval_ordered_with_timeout(INTERLEAVED, Duration::from_secs(300));
    let mut changes = vec![];
    for _ in 0..256 {
        let now = events(&r).join(",");
        if changes.last() != Some(&now) {
            changes.push(now);
        }
        match r.outcome() {
            HostVmOutcome::Paused { .. } => {
                assert!(matches!(
                    vm.step(),
                    HostVmOutcome::Evaluation(HostEvalOutcome::Failure(_))
                ));
                r = vm.step_ordered();
            }
            HostVmOutcome::Evaluation(_) => break,
        }
    }
    assert!(matches!(
        r.outcome(),
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(_))
    ));
    assert_eq!(changes, ["", "A", "A,stop", "A,stop,B"]);
    vm.pause_handle().request_pause();
    assert!(matches!(
        vm.eval_ordered(CHECK).outcome(),
        HostVmOutcome::Paused { .. }
    ));
    assert_eq!(events(&vm.resume_ordered()), ["A"]);
    assert_eq!(
        events(&vm.resume_ordered_with_input("go")),
        ["A", "stop", "B"]
    );
}

#[test]
fn ordered_rejection_leaves_legacy_ticket_and_sink_alone() {
    let mut s = HostSession::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let writes = Arc::clone(&seen);
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |line| {
        writes.lock().unwrap().push(line.to_owned())
    }));
    let ticket = s.cancel_handle();
    conflict(&s.eval_ordered_with_timeout("Print[77]", Duration::ZERO));
    conflict(&s.call_ordered("Print", &[HostTyped::Integer(77)]));
    assert!(seen.lock().unwrap().is_empty());
    assert!(matches!(s.eval(CHECK), HostEvalOutcome::InputRequired(_)));
    assert_eq!(*seen.lock().unwrap(), ["A", "B"]);
    ticket.cancel();
    s.clear_print_sink();
    conflict(&s.resume_ordered_with_input("wrong"));
    conflict(&s.eval_ordered("Print[77]"));
    let retired = successful_eval(s.eval("Print[77]"));
    assert!(retired.prints.is_empty());
    assert_eq!(retired.termination, Some(HostTerminationReason::Cancelled));
    assert_eq!(events(&s.eval_ordered("Print[88]")), ["88"]);
}

#[test]
fn ordered_panic_poison_and_reset_have_no_previous_cursor() {
    let mut s = HostSession::new();
    wait(&s.eval_ordered(CHECK), "one");
    s.reset();
    assert_eq!(events(&s.eval_ordered("Print[11]")), ["11"]);
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(|_| {
        panic!("panic after wait")
    }));
    let first = s.eval_for_adapter(r#"Message[General::stop];InputString["one"];Print[1]"#);
    assert_eq!(events(&first), ["stop"]);
    let error = s.resume_for_adapter("go");
    assert!(events(&error).is_empty());
    assert_eq!(
        failed_eval(error.into_outcome()).code,
        HostFailureCode::Panic
    );
    let poisoned = s.eval_ordered("Print[22]");
    assert!(events(&poisoned).is_empty());
    assert_eq!(
        failed_eval(poisoned.into_outcome()).code,
        HostFailureCode::Poisoned
    );
    s.reset();
    assert_eq!(events(&s.eval_ordered("Print[33]")), ["33"]);
}

#[test]
fn ordered_file_rollback_keeps_deferred_public_print() {
    let files = TempDirGuard::new("ordered-file");
    let path = files.write("batch.rum", &format!("marker=42\n{CHECK}\nPrint[999]"));
    let mut s = HostSession::new();
    successful_eval(s.eval("marker=0"));
    let ticket = s.cancel_handle();
    let first = s.eval_file_ordered(path);
    wait(&first, "one");
    assert_eq!(first.outcome().output_channels().0, ["A", "B"]);
    assert_eq!(events(&first), ["A"]);
    ticket.cancel();
    let retired = s.eval_ordered("Print[888]");
    assert_eq!(retired.outcome().output_channels().0, ["A", "B"]);
    assert_eq!(retired.outcome().output_channels().1.len(), 1);
    assert_eq!(
        events(&retired),
        ["A", "B", "cancel"],
        "Q1 deferred print survives rollback"
    );
    assert_eq!(successful_eval(s.eval("marker")).value.text, "0");
}

#[test]
fn ordered_wait_rejects_a_new_legacy_sink_until_it_is_cleared() {
    let mut s = HostSession::new();
    let first = s.eval_ordered(CHECK);
    wait(&first, "one");
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(|_| {
        panic!("rejected request must not write")
    }));
    conflict(&s.resume_ordered_with_input("wrong"));
    assert_eq!(
        failed_eval(s.resume_with_input("wrong")).code,
        HostFailureCode::Other
    );
    s.clear_print_sink();
    let done = s.resume_ordered_with_input("right");
    assert_eq!(events(&done), ["A", "stop", "B"]);
    assert_eq!(successful_eval(done.into_outcome()).value.text, "19");
}

#[test]
fn ordered_vm_cancel_retires_only_in_the_original_mode() {
    for ordered in [false, true] {
        let mut vm = HostSession::builder().build_suspension_vm();
        let ticket = vm.cancel_handle();
        vm.pause_handle().request_pause();
        let source = r#"Print["x"];Print["y"];7"#;
        if ordered {
            let mut wait = vm.eval_ordered(source);
            for _ in 0..128 {
                if wait.event_count() != 0 {
                    break;
                }
                wait = vm.step_ordered();
            }
            assert_eq!(events(&wait), ["x"]);
            ticket.cancel();
            assert!(
                matches!(vm.resume(),HostVmOutcome::Evaluation(HostEvalOutcome::Failure(e)) if e.code == HostFailureCode::Other)
            );
            let done = vm.step_ordered();
            assert_eq!(events(&done), ["x", "cancel"]);
        } else {
            assert!(matches!(vm.eval(source), HostVmOutcome::Paused { .. }));
            ticket.cancel();
            let rejected = vm.resume_ordered();
            assert!(
                matches!(rejected.outcome(),HostVmOutcome::Evaluation(HostEvalOutcome::Failure(e)) if e.code == HostFailureCode::Other)
            );
            assert_eq!(rejected.event_count(), 0);
            assert!(
                matches!(vm.step(),HostVmOutcome::Evaluation(HostEvalOutcome::Success(done)) if done.termination==Some(HostTerminationReason::Cancelled))
            );
        }
        ticket.cancel();
        assert_eq!(events(&vm.eval_ordered("Print[42]")), ["42"]);
    }
}
