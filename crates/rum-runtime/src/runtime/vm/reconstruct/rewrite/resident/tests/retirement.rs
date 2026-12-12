use super::*;

#[test]
fn a_second_interrupt_at_input_retires_each_live_cleanup_once() {
    let source = r#"WithCleanup[WithCleanup[(Replace[{1,2,3},z->0,{1}];InputString["after"]), journal=10*journal+1],journal=10*journal+2]"#;
    let mut reference = None;
    for ordinary in [true, false] {
        let mut s = session();
        s.eval_request("journal=0").unwrap();
        let cancel = s.request_cancel_handle();
        let (stop, log) = observed(|| {
            with_turn_observer(
                Box::new(move |m, s| {
                    stops::ordinary_at_options(m, ordinary);
                    if pending(m) == Some((Turn::Finish, 1)) {
                        s.vm_pause_handle().unwrap().request_pause();
                    }
                    Ok(())
                }),
                || s.eval_request(source),
            )
        });
        let stop = stop.unwrap_err();
        assert_eq!(stop.error, SessionRequestError::Paused);
        assert_eq!(log.len(), if ordinary { 0 } else { 6 });
        let wait = s.resume_paused_vm_request(false).unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("after")
            }
        );
        cancel.cancel();
        let done = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(
            done.messages
                .iter()
                .map(|m| (m.symbol.as_str(), m.tag.as_str()))
                .collect::<Vec<_>>(),
            [("General", "cancel")]
        );
        let next = s.eval_request("journal").unwrap();
        assert_eq!(next.value, Expr::small_integer(12));
        let result = (stop, wait, done, next);
        if ordinary {
            reference = Some(result);
        } else {
            assert_eq!(Some(result), reference);
        }
    }
}
