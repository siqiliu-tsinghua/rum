//! Park before Build. A successful definition, a stale route or cancellation
//! must never borrow a proof from a previous evaluation.
use super::*;
use crate::runtime::{EvalTerminationReason, SessionRequestError, suspension::AbandonReason};

fn parked(definition: bool, stock: bool) -> (Session, record::Recording) {
    let mut s = Session::new_suspension_vm();
    if !stock {
        reattest(&mut s);
    }
    let input = if definition {
        crate::runtime::test_builtins::register_test_sameq_builtin(&mut s);
        s.eval_request("Unprotect[Extract]").unwrap();
        let installed = s
            .eval_request(r#"Extract[t_,p_] /; SameQ[InputString[],"hit"] := 17"#)
            .unwrap();
        assert!(installed.messages.is_empty(), "{installed:?}");
        "MemoryConstrained[Extract[{42},{{1}}],8388608,blocked]"
    } else {
        "MemoryConstrained[Extract[{InputString[]},{{1}}],8388608,blocked]"
    };
    let (out, log) = observe(&mut s, input);
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    assert!(log.waiting.is_some());
    no_extract(&log);
    (s, log)
}

fn no_extract(log: &record::Recording) {
    assert!(!log.events.iter().any(|e| {
        e.key.name == Symbol::system("Extract") || matches!(e.action, Action::Plan(_))
    }));
}

#[test]
fn only_a_fresh_resumed_miss_or_argument_can_select() {
    for stock in [true, false] {
        for (definition, input, expected) in [
            (true, "hit", "17"),
            (true, "miss", "{42}"),
            (false, "x", r#"{"x"}"#),
        ] {
            let (mut s, log) = parked(definition, stock);
            let token = log.waiting.unwrap();
            let (out, log) = log.resume(&mut s, token, input);
            let out = out.unwrap();
            assert_eq!(out.value, s.lower_text(expected).unwrap());
            assert!(out.messages.is_empty());
            assert!(!log.matches(&s, token));
            assert!(log.waiting.is_none());
            assert!(s.active_memory_limit().is_none());
            if input == "hit" {
                no_extract(&log);
            } else {
                let expected = if stock { Ok(()) } else { Err(Gap::Skipped) };
                assert_eq!(coverage(&log.events, Place::Extract), expected);
                let calls: Vec<_> = log
                    .events
                    .iter()
                    .filter(|e| {
                        e.key.name == Symbol::system("Extract") && e.action == Action::Enter
                    })
                    .collect();
                assert_eq!(calls.len(), 1);
                assert_eq!(calls[0].key.segment, 1);
                assert!(calls[0].key.generation.is_some());
            }
        }
    }
}

#[test]
fn reinstallation_cancellation_and_abandonment_prevent_use_on_resume() {
    for definition in [true, false] {
        let (mut s, log) = parked(definition, true);
        let token = log.waiting.unwrap();
        reattest(&mut s);
        let (out, log) = log.resume(&mut s, token, "miss");
        assert!(matches!(
            out.unwrap_err().error,
            SessionRequestError::Other { message }
                if message == "suspension VM: stale VM binding for Extract"
        ));
        no_extract(&log);
        assert!(s.active_memory_limit().is_none());

        let (mut s, log) = parked(definition, true);
        let token = log.waiting.unwrap();
        s.request_cancel_handle().cancel();
        let (out, log) = log.resume(&mut s, token, "miss");
        assert_eq!(
            out.unwrap().termination,
            Some(EvalTerminationReason::Cancelled)
        );
        no_extract(&log);
        assert!(s.active_memory_limit().is_none());

        let (mut s, log) = parked(definition, true);
        let token = log.waiting.unwrap();
        assert_eq!(
            s.abandon_pending_suspension(AbandonReason::CancelledRequest),
            AbandonReason::CancelledRequest
        );
        assert!(!log.matches(&s, token));
        assert!(s.pending_suspension_generation().is_none());
        assert!(s.active_memory_limit().is_none());
        assert!(s.retention_snapshot().is_none());
    }
}
