//! Exercise stack unwinding at real allocation and selection boundaries.
use super::*;

#[test]
fn every_acquired_buffer_is_released_on_panic() {
    for at in 0..=4 {
        let mut s = Session::new();
        let rollback = s.capture_evaluation_rollback_snapshot();
        let (out, log) = record::inject(&mut s, REQUEST, at, Fault::Unwind);
        assert_eq!(
            out.unwrap_err().downcast_ref::<&str>(),
            Some(&"unlinked Extract buffer")
        );
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
        assert!(log.stack.is_empty());
        assert_eq!(
            log.events
                .iter()
                .filter(|e| e.action == Action::Plan(Step::Unwind))
                .count(),
            1
        );
        assert!(
            !log.events
                .iter()
                .any(|e| matches!(e.action, Action::Transfer(_)))
        );
        s.restore_evaluation_rollback_snapshot(rollback);
        assert_eq!(s.active_memory_limit(), None);
        assert_eq!(s.retention_snapshot(), None);
    }
}

#[test]
fn cancellation_and_panic_after_each_copy_release_the_prefix() {
    let input = "MemoryConstrained[Extract[{{42}},{{1},{1},{1}}],8388608,blocked]";
    for n in 1..=3 {
        for fault in [Fault::Cancel, Fault::Unwind] {
            let mut s = Session::new();
            let rollback = s.capture_evaluation_rollback_snapshot();
            let _ticket = s.request_cancel_handle();
            let (out, log) = record::inject(&mut s, input, 4 + n, fault);
            if matches!(fault, Fault::Cancel) {
                assert_eq!(
                    out.unwrap().unwrap().termination,
                    Some(crate::runtime::EvalTerminationReason::Cancelled)
                );
            } else {
                assert_eq!(
                    out.unwrap_err().downcast_ref::<&str>(),
                    Some(&"partial Extract result")
                );
                s.restore_evaluation_rollback_snapshot(rollback);
            }
            assert!(log.stack.is_empty());
            assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
            let count =
                |test: fn(Action) -> bool| log.events.iter().filter(|e| test(e.action)).count();
            assert_eq!(
                count(|a| matches!(a, Action::Abandon(_) | Action::Plan(Step::Unwind))),
                1
            );
            assert_eq!(count(|a| matches!(a, Action::Transfer(_))), 0);
            assert_eq!(count(|a| matches!(a, Action::Admit { .. })), 5 + n);
            assert_eq!(count(|a| matches!(a, Action::Plan(Step::Released(_)))), 4);
            assert_eq!(s.active_memory_limit(), None);
            assert_eq!(s.retention_snapshot(), None);
            drop(s);
            assert_eq!(log.observed_prefix.len(), n);
            assert!(
                log.observed_prefix.iter().all(|edge| !edge.is_alive()),
                "abandoned clone survived its request"
            );
        }
    }
}
