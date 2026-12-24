//! CLI sink ownership is external to capture and file transactions.
use super::*;
use std::sync::{Arc, Mutex};

fn install(s: &mut Session, limit: usize) -> Arc<Mutex<Vec<String>>> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let target = Arc::clone(&lines);
    assert!(s.set_ordered_print_sink(
        Box::new(ClosurePrintSink::assert_bounded_destruction(move |line| {
            target.lock().unwrap().push(line.to_string());
        })),
        limit
    ));
    lines
}

fn assert_queue(s: &Session, expected: &[&str]) {
    let queue = &s.ordered_writer.as_ref().unwrap().queued;
    assert_eq!(
        queue.iter().map(|(_, line)| &**line).collect::<Vec<_>>(),
        expected
    );
    let bytes = size_of::<OrderedWriter>()
        + queue.capacity() * size_of::<(OutputStamp, String)>()
        + queue.iter().map(|(_, line)| line.capacity()).sum::<usize>();
    assert_eq!(
        session_breakdown(s).field("ordered_writer"),
        Bytes::Exact(bytes)
    );
    assert_eq!(
        s.walked_memory_owner_bytes(MemoryOwner::OrderedWriter),
        bytes,
        "Q1 queued line ownership"
    );
    if expected.is_empty() {
        assert_eq!(queue.capacity(), 0);
    }
}

#[test]
fn ordered_writer_handles_partial_drain_and_two_pauses() {
    for cancelled in [false, true] {
        let mut s = session_with_test_control_builtins();
        s.resource_limits.eval_memory_limit = Some(1_000_000_000);
        let lines = install(&mut s, 4_096);
        assert!(matches!(
            s.eval_request("Print[99]").unwrap_err().error,
            SessionRequestError::Other { .. }
        ));
        let ticket = s.request_cancel_handle();
        let first = s.eval_ordered_request(r#"Print["open"];Message[General::stop];Print["first"];Check[(Message[General::stop];Print["second"];InputString["one"];Print["second"];InputString["two"];9),0]"#);
        waiting(&first, "one");
        assert_eq!(*lines.lock().unwrap(), ["open"]);
        assert_eq!(events(&first), ["stop", "first"]);
        assert_queue(&s, &["second"]);
        s.clear_print_sink();
        assert_queue(&s, &["second"]);
        assert!(!s.set_ordered_print_sink(
            Box::new(ClosurePrintSink::assert_bounded_destruction(|_| {})),
            1
        ));
        let second = s.resume_eval_ordered_request_with_input("a");
        waiting(&second, "two");
        assert_eq!(events(&second), ["stop", "first"]);
        assert_queue(&s, &["second", "second"]);
        if cancelled {
            ticket.cancel();
            let final_view = s.eval_ordered_request("Print[99]");
            assert_eq!(
                events(&final_view),
                ["stop", "first", "second", "second", "cancel"]
            );
        } else {
            let final_view = s.resume_eval_ordered_request_with_input("b");
            assert_eq!(
                events(&final_view),
                ["stop", "first", "stop", "second", "second"]
            );
        }
        assert_queue(&s, &[]);
        assert_eq!(*lines.lock().unwrap(), ["open"]);
        s.clear_print_sink();
        assert_eq!(s.walked_memory_owner_bytes(MemoryOwner::OrderedWriter), 0);
        assert_eq!(s.eval_request("Print[9]").unwrap().prints, ["9"]);
    }
}

#[test]
fn ordered_writer_queue_limit_preserves_only_accepted_lines() {
    for armed in [false, true] {
        let mut s = session_with_test_control_builtins();
        s.resource_limits.eval_memory_limit = armed.then_some(1_000_000_000);
        let lines = install(&mut s, size_of::<(OutputStamp, String)>() + 16);
        let view = s.eval_ordered_request(
            r#"Print["open"];Message[General::stop];Print["kept"];Print["full"];Print["never"]"#,
        );
        assert_eq!(*lines.lock().unwrap(), ["open"]);
        assert_eq!(
            events(&view),
            ["stop", "kept", "memlim"],
            "Q1 queue bound and failure order"
        );
        assert_eq!(
            view.into_outcome().unwrap().termination,
            Some(EvalTerminationReason::MemoryLimit)
        );
        assert_queue(&s, &[]);
    }
}

#[test]
fn ordered_writer_display_limit_restores_monitor_owner() {
    let mut s = session_with_test_control_builtins();
    let lines = install(&mut s, 0);
    let view = s.eval_ordered_request(r#"Message[General::stop];Monitor[7,1]"#);
    assert_eq!(events(&view), ["stop", "memlim"], "{view:?}");
    assert_eq!(
        view.into_outcome().unwrap().termination,
        Some(EvalTerminationReason::MemoryLimit)
    );
    assert!(s.monitor_scopes.is_empty());
    assert!(s.monitor_callbacks_enabled);
    assert!(lines.lock().unwrap().is_empty());
    assert_queue(&s, &[]);
}

#[test]
fn ordered_writer_rollback_drops_diagnostic_and_delivers_external_print() {
    let dir = TempDirGuard::new("ordered-file-sink");
    let path = dir.write(
        "ordered.rum",
        r#"Print["open"]; Message[General::stop];Print["kept"];Exit[6]"#,
    );
    let mut s = session_with_test_control_builtins();
    install_test_file_io(&mut s);
    let lines = install(&mut s, 1024);
    let view = s.eval_file_ordered_request(path);
    assert_eq!(*lines.lock().unwrap(), ["open"]);
    assert_eq!(events(&view), ["kept"], "Q1 sink line survives rollback");
    assert!(matches!(
        view.into_outcome().unwrap_err().error,
        SessionRequestError::Exit { code: 6 }
    ));
    assert_queue(&s, &[]);
}

#[test]
fn ordered_writer_releases_queue_before_a_new_unblocked_print() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(1_000_000_000);
    let lines = install(&mut s, size_of::<(OutputStamp, String)>() + 16);
    let first = s.eval_ordered_request(
        r#"Quiet[(Message[General::stop];Print["held"])];Print["go"];InputString["one"];Print["end"];7"#,
    );
    waiting(&first, "one");
    assert_eq!(
        *lines.lock().unwrap(),
        ["held", "go"],
        "Q1 immediate release after suppression"
    );
    assert!(events(&first).is_empty());
    assert_queue(&s, &[]);
    let done = s.resume_eval_ordered_request_with_input("yes");
    assert!(done.outcome().is_ok() && events(&done).is_empty());
    assert_eq!(*lines.lock().unwrap(), ["held", "go", "end"]);
}

#[test]
fn ordered_writer_releases_an_older_line_before_a_different_message() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(1_000_000_000);
    let lines = install(&mut s, size_of::<(OutputStamp, String)>() + 16);
    let view = s.eval_ordered_request(r#"Quiet[(Message[General::stop];Print["released"])];Message[General::stop];Print["held"];7"#);
    assert_eq!(
        *lines.lock().unwrap(),
        ["released"],
        "Q1 later blocker is distinct"
    );
    assert_eq!(events(&view), ["stop", "held"], "Q1 reuse released slot");
    assert_eq!(view.into_outcome().unwrap().value.to_string(), "7");
    assert_queue(&s, &[]);
}
