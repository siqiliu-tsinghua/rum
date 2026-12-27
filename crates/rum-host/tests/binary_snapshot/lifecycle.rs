use super::*;
use rum_host::{ClosurePrintSink, HostConfig, HostResourceLimits, HostTerminationReason};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn image(source: &str) -> Vec<u8> {
    let mut s = HostSession::new();
    value(&mut s, source);
    s.snapshot_to_bytes().unwrap()
}

fn sink(s: &mut HostSession) -> Arc<Mutex<Vec<String>>> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let output = lines.clone();
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |line| {
        output.lock().unwrap().push(line.to_owned());
    }));
    lines
}

fn wait(s: &mut HostSession) {
    let out = s.eval_with_timeout(
        r#"WithCleanup[(Print["prefix"]; InputString["waiting"]), Print["cleanup"]]"#,
        Duration::from_secs(60),
    );
    let HostEvalOutcome::InputRequired(r) = out else {
        panic!("{out:?}")
    };
    assert_eq!(r.request.prompt, "waiting");
    assert_eq!(s.pending_input_request(), Some(r.request));
    assert!(r.prints.is_empty());
}

#[test]
fn failed_import_keeps_wait_sink_handle_and_definitions_live() {
    let mut s = HostSession::builder()
        .with_config(
            HostConfig::default().with_resource_limits(HostResourceLimits {
                integer_work_limit: 1,
                ..Default::default()
            }),
        )
        .build();
    value(&mut s, "keep=11");
    let lines = sink(&mut s);
    let bad = image("a=1;keep=99;z=18446744073709551616");
    for cancel in [false, true] {
        let owner = s.cancel_handle();
        wait(&mut s);
        let before = s.snapshot_to_bytes().unwrap();
        let pending = s.pending_input_request().unwrap();
        failure(
            s.restore_from_bytes(&bad).unwrap_err(),
            "snapshot restore failed: snapshot integer work limit",
        );
        assert_eq!(s.pending_input_request(), Some(pending));
        assert_eq!(s.snapshot_to_bytes().unwrap(), before);
        assert_eq!(*lines.lock().unwrap(), ["prefix"]);
        if cancel {
            owner.cancel();
        }
        let result = s.resume_with_input("accepted");
        let HostEvalOutcome::Success(r) = result else {
            panic!("{result:?}")
        };
        if cancel {
            assert_eq!(r.termination, Some(HostTerminationReason::Cancelled));
        } else {
            assert_eq!(r.termination, None);
            assert_eq!(r.value.text, "\"accepted\"");
        }
        assert!(r.prints.is_empty());
        assert_eq!(*lines.lock().unwrap(), ["prefix", "cleanup"]);
        lines.lock().unwrap().clear();
        assert_eq!(value(&mut s, "{keep,a,z}"), "List[11, a, z]");
    }
}

#[test]
fn successful_import_discards_wait_without_cleanup_and_retires_old_handles_and_sink() {
    let bytes = image("fresh=42");
    let mut s = HostSession::new();
    let lines = sink(&mut s);
    let old = s.cancel_handle();
    wait(&mut s);
    s.restore_from_bytes(&bytes).unwrap();
    assert!(s.pending_input_request().is_none());
    let HostEvalOutcome::Failure(f) = s.resume_with_input("stale") else {
        panic!("retired wait resumed")
    };
    failure(f, "no suspended evaluation is waiting for host input");
    let HostEvalOutcome::InputRequired(r) = s.eval(r#"Print["buffered"];InputString["fresh"]"#)
    else {
        panic!("no fresh input owner")
    };
    assert_eq!(r.request.prompt, "fresh");
    assert_eq!(r.prints, ["buffered"]);
    old.cancel();
    let HostEvalOutcome::Success(done) = s.resume_with_input("live") else {
        panic!("fresh wait was lost")
    };
    assert_eq!(done.value.text, "\"live\"");
    assert_eq!(done.termination, None);
    assert_eq!(*lines.lock().unwrap(), ["prefix"]);
    assert_eq!(value(&mut s, "fresh"), "42");
}

#[test]
fn queues_and_reservations_follow_the_target_only_until_success() {
    let mut source = HostSession::new();
    source.queue_input_response("source queue");
    let empty = source.snapshot_to_bytes().unwrap();
    let mut s = HostSession::new();
    s.queue_input_response("target queue");
    failure(
        s.restore_from_bytes(b"").unwrap_err(),
        "snapshot restore failed: truncated image",
    );
    assert_eq!(value(&mut s, "InputString[]"), "\"target queue\"");
    s.queue_input_response("discard");
    let old = s.cancel_handle();
    s.restore_from_bytes(&empty).unwrap();
    old.cancel();
    assert!(matches!(
        s.eval("InputString[]"),
        HostEvalOutcome::InputRequired(_)
    ));
    let HostEvalOutcome::Success(r) = s.resume_with_input("new") else {
        panic!("no new input owner")
    };
    assert_eq!(r.value.text, "\"new\"");
    assert_eq!(value(&mut source, "InputString[]"), "\"source queue\"");
}

#[test]
fn poison_survives_rejection_and_clears_after_a_complete_import() {
    let bytes = image("new=42");
    let mut s = HostSession::new();
    value(&mut s, "keep=11");
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(|_| {
        panic!("sink")
    }));
    let HostEvalOutcome::Failure(panic) = s.eval("Print[1]") else {
        panic!("test sink must poison the session")
    };
    assert_eq!(panic.code, HostFailureCode::Panic);
    let before = s.definitions();
    failure(
        s.restore_from_bytes(b"keep=99\n").unwrap_err(),
        "snapshot restore failed: wrong snapshot magic",
    );
    assert_eq!(s.definitions(), before);
    let HostEvalOutcome::Failure(poisoned) = s.eval("1") else {
        panic!("lost poison")
    };
    assert_eq!(poisoned.code, HostFailureCode::Poisoned);
    s.restore_from_bytes(&bytes).unwrap();
    let HostEvalOutcome::Success(done) = s.eval("Print[new];{new,keep}") else {
        panic!("restore must clear the old poison and sink")
    };
    assert_eq!(done.prints, ["42"]);
    assert_eq!(done.value.text, "List[42, keep]");
}

#[test]
fn panic_during_retirement_is_caught_and_poisons_the_boundary() {
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("retiring test sink");
        }
    }
    let bytes = image("new=42");
    let mut s = HostSession::new();
    let guard = PanicOnDrop;
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |_| {
        let _ = &guard;
    }));
    let panic = s.restore_from_bytes(&bytes).unwrap_err();
    assert_eq!(panic.code, HostFailureCode::Panic);
    assert!(panic.message.contains("retiring test sink"));
    let HostEvalOutcome::Failure(poisoned) = s.eval("new") else {
        panic!("lost poison")
    };
    assert_eq!(poisoned.code, HostFailureCode::Poisoned);
    s.restore_from_bytes(&bytes).unwrap();
    assert_eq!(value(&mut s, "new"), "42");
}

#[test]
fn target_import_limits_reject_an_otherwise_valid_image() {
    let bytes = image("a=1;b=HoldComplete[f[2]]");
    for (limits, reason) in [
        (
            HostResourceLimits {
                eval_memory_limit: Some(0),
                ..Default::default()
            },
            "restored definitions exceed memory limit",
        ),
        (
            HostResourceLimits {
                recursion_limit: 1,
                ..Default::default()
            },
            "expression depth or node limit",
        ),
        (
            HostResourceLimits {
                native_stack_limit: 0,
                ..Default::default()
            },
            "snapshot native stack limit",
        ),
    ] {
        let mut s = HostSession::builder()
            .with_config(HostConfig::default().with_resource_limits(limits))
            .build();
        let before = s.snapshot_to_bytes().unwrap();
        failure(
            s.restore_from_bytes(&bytes).unwrap_err(),
            &format!("snapshot restore failed: {reason}"),
        );
        assert_eq!(s.snapshot_to_bytes().unwrap(), before);
        assert!(s.definitions().is_empty());
    }
    let mut control = HostSession::new();
    control.restore_from_bytes(&bytes).unwrap();
    assert_eq!(control.snapshot_to_bytes().unwrap(), bytes);
}

#[test]
fn matcher_rebuild_over_budget_cannot_publish_earlier_definitions() {
    // Each implicit default copies the string head into the rebuilt matcher.
    // Even the large image fits in 80 KiB. Its matcher alone exceeds 4 MiB.
    let make = |count| {
        let head = "h".repeat(65_536);
        let args = vec!["Optional[0]"; count].join(",");
        image(&format!(r#"a=1;keep=99;z["{head}"[{args}]]:=7"#))
    };
    let small = make(4);
    let large = make(100);
    assert!(large.len() < 80 * 1024);
    let mut control = HostSession::new();
    control.restore_from_bytes(&large).unwrap();
    assert_eq!(control.snapshot_to_bytes().unwrap(), large);

    let mut s = HostSession::builder()
        .with_config(
            HostConfig::default().with_resource_limits(HostResourceLimits {
                eval_memory_limit: Some(4 * 1024 * 1024),
                ..Default::default()
            }),
        )
        .build();
    value(&mut s, "keep=11");
    let lines = sink(&mut s);
    wait(&mut s);
    let pending = s.pending_input_request().unwrap();
    let before = s.snapshot_to_bytes().unwrap();
    failure(
        s.restore_from_bytes(&large).unwrap_err(),
        "snapshot restore failed: restored definitions exceed memory limit",
    );
    assert_eq!(s.pending_input_request(), Some(pending));
    assert_eq!(s.snapshot_to_bytes().unwrap(), before);
    assert_eq!(*lines.lock().unwrap(), ["prefix"]);
    let HostEvalOutcome::Success(done) = s.resume_with_input("live") else {
        panic!("failed reconstruction lost the request")
    };
    assert_eq!(done.value.text, "\"live\"");
    assert_eq!(*lines.lock().unwrap(), ["prefix", "cleanup"]);
    assert_eq!(value(&mut s, "{a,keep}"), "List[a, 11]");
    s.restore_from_bytes(&small).unwrap();
    assert_eq!(value(&mut s, "{a,keep}"), "List[1, 99]");
}
