//! No new output can be detected from one clock check. Older history still
//! belongs to the session, and a stale $MessageList must still be retired.
use super::*;

#[test]
fn ordered_empty_input_request_keeps_older_history_outside_its_cut() {
    for ordered in [false, true] {
        let mut s = session_with_test_control_builtins();
        for _ in 0..256 {
            s.push_accounted_prints("old".into());
            s.push_message_unchecked("General", "stop", "old");
        }
        let stamp = s.output_mark();
        let source = r#"InputString["one"];InputString["two"];7"#;
        RANGE_SEARCHES.set(0);
        let done = if ordered {
            let first = s.eval_ordered_request(source);
            waiting(&first, "one");
            assert_eq!(first.event_count(), 0);
            let second = s.resume_eval_ordered_request_with_input("a");
            waiting(&second, "two");
            assert_eq!(second.event_count(), 0);
            let done = s.resume_eval_ordered_request_with_input("b");
            assert_eq!(done.event_count(), 0);
            done.into_outcome().unwrap()
        } else {
            for wait in [
                s.eval_request(source),
                s.resume_eval_request_with_input("a"),
            ] {
                assert!(matches!(
                    wait.unwrap_err().error,
                    SessionRequestError::InputRequired { .. }
                ));
            }
            s.resume_eval_request_with_input("b").unwrap()
        };
        assert!(done.prints.is_empty() && done.messages.is_empty() && done.trace.is_empty());
        assert_eq!(s.output_mark(), stamp);
        assert_eq!(s.prints.len(), 256);
        assert_eq!(s.messages.len(), 256);
        assert_eq!(RANGE_SEARCHES.get(), 0, "Q1 zero-output request history");
        assert_eq!(done.value.to_string(), "7");
        assert!(s.pending_request.is_none());
    }
}

#[test]
fn ordered_empty_request_clears_last_message_list_at_wait_and_completion() {
    let mut s = session_with_test_control_builtins();
    for wait in [false, true] {
        assert_eq!(
            s.eval_request("Message[General::stop]")
                .unwrap()
                .messages
                .len(),
            1
        );
        assert_eq!(s.last_message_list.len(), 1);
        if wait {
            let first = s.eval_ordered_request(r#"InputString["one"];7"#);
            waiting(&first, "one");
            assert!(s.last_message_list.is_empty());
            assert!(
                s.resume_eval_ordered_request_with_input("ok")
                    .outcome()
                    .is_ok()
            );
        } else {
            assert!(s.eval_ordered_request("7").outcome().is_ok());
        }
        assert!(s.last_message_list.is_empty());
    }
}
