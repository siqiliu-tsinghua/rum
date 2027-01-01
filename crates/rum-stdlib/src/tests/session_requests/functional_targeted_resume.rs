use crate::install_core;
use rum_runtime::{Session, SessionRequestError};

fn core_session() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session
}

#[test]
fn resume_eval_request_with_input_can_finish_mapat_callback_loop() {
    for name in ["MapAt", "NativeMapAt"] {
        resume_association_values(name);
    }

    let mut session = core_session();

    let first = session
        .eval_request(
            "MapAt[Function[List[InputString[\"mapat: \"], Slot[1]]], {a, b}, {{1}, {2}}]",
        )
        .expect_err("MapAt callback should suspend on the first target");
    assert_input_prompt(&first.error, "mapat: ");

    let second = session
        .resume_eval_request_with_input("one")
        .expect_err("MapAt should continue to the second target after resuming the first");
    assert_input_prompt(&second.error, "mapat: ");

    let response = session
        .resume_eval_request_with_input("two")
        .expect("MapAt should finish after the second resumed callback");

    assert_eq!(
        response.value.to_string(),
        "List[List[\"one\", a], List[\"two\", b]]"
    );
    assert!(session.pending_input_request().is_none());
}

#[test]
fn resume_eval_request_with_input_can_finish_subsetmap_callback_and_final_eval() {
    let mut session = core_session();
    session
        .eval_text("f[x, b] := InputString[\"final: \"]")
        .unwrap();

    let operator = session
        .eval_request(
            "SubsetMap[Function[List[If[SameQ[InputString[\"subset: \"], \"go\"], x, y]]], f[a, b], {1}]",
        )
        .expect_err("SubsetMap operator should suspend before replacements are applied");
    assert_input_prompt(&operator.error, "subset: ");

    let final_eval = session
        .resume_eval_request_with_input("go")
        .expect_err("SubsetMap should evaluate the replaced expression after the operator resumes");
    assert_input_prompt(&final_eval.error, "final: ");

    let response = session
        .resume_eval_request_with_input("done")
        .expect("SubsetMap should finish the resumed final evaluation");

    assert_eq!(response.value.to_string(), "\"done\"");
    assert!(session.pending_input_request().is_none());
}

fn assert_input_prompt(error: &SessionRequestError, expected: &str) {
    match error {
        SessionRequestError::InputRequired { request } => {
            assert_eq!(request.prompt, expected);
        }
        other => panic!("expected input-required failure, got {other:?}"),
    }
}

fn resume_association_values(name: &str) {
    use rum_runtime::{BuiltinSpec, EvalTerminationReason};
    let mut s = core_session();
    let spec = *s
        .registered_builtin_specs()
        .find(|spec| spec.name == "MapAt")
        .unwrap();
    s.register_builtin(BuiltinSpec::ordinary(
        "NativeMapAt",
        "native MapAt",
        spec.handler.unwrap(),
        spec.memory_growth,
    ));
    s.eval_request(
        r#"cb[x_] := pair[InputString["value"],x]; n=0; src=<|a->1,b:>n++,c->3,d->4|>;"#,
    )
    .unwrap();
    let input = format!("MemoryConstrained[{name}[cb,src,All],1000000000]");
    let first = s.eval_request(&input).unwrap_err();
    assert_input_prompt(&first.error, "value");
    let shadow = s.accounting_shadow().unwrap();
    let mut previous = 0;
    for answer in ["left", "middle"] {
        let snapshot = shadow.snapshot();
        assert_eq!(snapshot.live, 0);
        assert_eq!(snapshot.pushes, snapshot.pops);
        assert!(snapshot.pushes > previous);
        previous = snapshot.pushes;
        let wait = s.resume_eval_request_with_input(answer).unwrap_err();
        assert_input_prompt(&wait.error, "value");
    }
    let result = s.resume_eval_request_with_input("right").unwrap();
    assert!(result.messages.is_empty());
    assert_eq!(
        result.value,
        s.lower_text(r#"<|a->pair["left",1],b:>cb[n++],c->pair["middle",3],d->pair["right",4]|>"#)
            .unwrap()
    );
    let done = shadow.snapshot();
    assert_eq!(done.arms, 1);
    assert!(done.pushes > previous);
    assert_eq!(done.suspends, done.resumes);
    assert_eq!(done.live, 0);
    assert_eq!(done.pushes, done.pops);
    assert!(s.pending_input_request().is_none());

    let paused = s.vm_pause_handle().unwrap();
    for answer in ["left", "middle", "right"] {
        s.queue_input_response(answer);
    }
    paused.request_pause();
    let mut stepped = s.eval_request(&input);
    let mut steps = 0;
    while matches!(&stepped, Err(e) if e.error == SessionRequestError::Paused) {
        assert!(s.vm_paused());
        steps += 1;
        assert!(steps < 5000, "pause loop did not advance");
        stepped = s.resume_paused_vm_request(true);
    }
    let queued = stepped.unwrap();
    assert!(steps > 1);
    assert_eq!(queued.value, result.value);
    assert_eq!(queued.messages, result.messages);
    assert!(!s.vm_paused());
    assert!(s.pending_input_request().is_none());

    for skip in 0..3 {
        let handle = s.request_cancel_handle();
        let mut wait = s.eval_request(&input).unwrap_err();
        for _ in 0..skip {
            assert_input_prompt(&wait.error, "value");
            wait = s.resume_eval_request_with_input("skip").unwrap_err();
        }
        assert_input_prompt(&wait.error, "value");
        handle.cancel();
        let cancelled = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(
            cancelled.termination,
            Some(EvalTerminationReason::Cancelled)
        );
        assert!(s.pending_input_request().is_none());
        assert!(s.accounting_context().is_none());
        assert_eq!(
            s.eval_request("{src,n}").unwrap().value,
            s.lower_text("{<|a->1,b:>n++,c->3,d->4|>,0}").unwrap()
        );
    }
}
