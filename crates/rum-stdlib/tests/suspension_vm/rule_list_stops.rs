//! A parked request may acquire an observer or lose its waiting input. Compare
//! the whole transcript and the following request, not only the rule values.
use super::*;

fn setup(ordinary: bool) -> Session {
    let mut s = Session::new_suspension_vm();
    rum_stdlib::install_core(&mut s);
    if ordinary {
        drop(s.vm_pause_handle().unwrap());
    }
    s.eval_request("r={a->1,b->2,c->3};samples=0;journal=0;probe::read=\"reading\"")
        .unwrap();
    s
}

#[test]
fn monitor_callback_messages_and_prints_survive_the_wait() {
    let mut reference = None;
    for ordinary in [true, false] {
        let mut s = setup(ordinary);
        let wait = s.eval_request(r#"Monitor[(Print["before"];Message[probe::read];{r,InputString["continue"],r}),0,EvaluationMonitor:>(samples=samples+1)]"#).unwrap_err();
        assert!(
            matches!(&wait.error, SessionRequestError::InputRequired{request} if request.prompt=="continue")
        );
        assert!(!wait.messages.is_empty() && !wait.prints.is_empty());
        s.enable_tracing(true); // Live observer change on the parked parent.
        let done = s.resume_eval_request_with_input("reply").unwrap();
        assert_eq!(
            done.value,
            s.lower_text(r#"{{a->1,b->2,c->3},"reply",{a->1,b->2,c->3}}"#)
                .unwrap()
        );
        let next = s.eval_request("samples").unwrap();
        assert_ne!(next.value, int(0), "no Monitor callback ran");
        let record = (wait, done, next);
        if ordinary {
            reference = Some(record);
        } else {
            assert_eq!(Some(record), reference);
        }
    }
}

#[test]
fn abandoning_input_after_a_read_keeps_inner_first_retirement() {
    let mut reference = None;
    for ordinary in [true, false] {
        let mut s = setup(ordinary);
        let cancel = s.request_cancel_handle();
        let wait=s.eval_request(r#"WithCleanup[WithCleanup[(r;InputString["abandon"]),journal=10*journal+1],journal=10*journal+2]"#).unwrap_err();
        assert!(
            matches!(&wait.error,SessionRequestError::InputRequired{request} if request.prompt=="abandon")
        );
        cancel.cancel();
        let done = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(
            done.termination,
            Some(rum_runtime::EvalTerminationReason::Cancelled)
        );
        assert!(s.pending_input_request().is_none());
        let next = s.eval_request("{journal,r}").unwrap();
        assert_eq!(next.value, s.lower_text("{12,{a->1,b->2,c->3}}").unwrap());
        let record = (wait, done, next);
        if ordinary {
            reference = Some(record);
        } else {
            assert_eq!(Some(record), reference);
        }
    }
}
