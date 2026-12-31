//! Test the saved handler across real input requests, including cancellation.
use super::*;

#[test]
fn saved_fold_inner_drive_can_reuse_the_slot_before_the_outer_callback_returns() {
    let mut session = owner_session();
    reset();
    let body = r#"InputString["outer"]; Last[SavedFold[Plus, 0, {7}]] + i"#;
    let first = session.eval_request(&saved(body)).unwrap_err();
    assert!(matches!(
        first.error,
        SessionRequestError::InputRequired { .. }
    ));
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    let resumed = session.resume_eval_request_with_input("go").unwrap();
    assert!(equals(&mut session, &resumed.value, "{0,8}"));
    assert_eq!(session.retained_cursor_live_entries(), (0, 0));
    assert_eq!(session.retained_cursor_discipline(), Ok(()));
}

fn assert_released(s: &Session, releases: usize) {
    assert_eq!(s.retained_cursor_live_entries(), (0, 0));
    assert_eq!(s.retained_cursor_discipline(), Ok(()));
    let snapshot = s.retention_snapshot().unwrap();
    assert_eq!((snapshot.live, snapshot.bytes), (0, Some(0)));
    assert_eq!(snapshot.releases, releases);
}

#[test]
fn saved_fold_armed_freeze_successor_and_completion_or_cancellation_release_each_lease_once() {
    for cancel_after in [Some(1), Some(2), None] {
        let mut session = owner_session();
        let mut limits = session.resource_limits();
        limits.eval_memory_limit = Some(1_000_000_000);
        session.set_resource_limits(limits);
        reset();
        let handle = session.request_cancel_handle();
        let source = saved_items(r#"Tick[]; OwnerProbe[]; InputString["w"]; a+i"#, "1,2");
        for wait in 1..=2 {
            let failure = if wait == 1 {
                session.eval_request(&source)
            } else {
                session.resume_eval_request_with_input("go1")
            }
            .unwrap_err();
            assert!(
                matches!(failure.error, SessionRequestError::InputRequired { request } if request.prompt == "w")
            );
            assert_eq!(TICKS.with_borrow(|n| *n), wait);
            assert_released(&session, wait);
            PROBES.with_borrow(|probes| {
                assert_eq!(probes.len(), wait);
                if wait == 1 {
                    assert!(matches!(probes[0], (1, 0, 1.., 0)));
                } else {
                    assert_eq!(probes[1], (0, 0, 0, 0));
                }
            });
            if cancel_after == Some(wait) {
                handle.cancel();
                session
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap();
                assert_released(&session, wait);
                assert!(session.pending_input_request().is_none());
                break;
            }
        }
        if cancel_after.is_none() {
            let answer = session.resume_eval_request_with_input("go2").unwrap();
            assert_released(&session, 3);
            assert!(equals(&mut session, &answer.value, "{0,1,3}"));
        }
        assert_eq!(
            session.eval_request("42").unwrap().value,
            Expr::small_integer(42)
        );
    }
}
