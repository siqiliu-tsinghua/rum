#[test]
fn original_dynamic_scope_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C3b",
        rum_runtime::kernel_api::vm_scope::FAMILY,
        include_str!("inventory/vm-scope-c3b.tsv"),
        (29, 53, 84, 422),
    );
}

#[derive(Clone, Copy, Debug)]
enum CancelAt {
    Waiting,
    ExpiredDeadline,
    DuringCleanup,
}

#[test]
fn retirement_uses_the_request_deadline_and_each_new_interrupt() {
    use rum_core::Expr;
    use rum_runtime::{EvalTerminationReason, SessionRequestError, kernel_api::ClosurePrintSink};
    use std::time::Duration;

    for (case, expected, skipped) in [
        (CancelAt::Waiting, [1, 1, 1, 0], 0),
        (CancelAt::ExpiredDeadline, [0, 0, 0, 0], 2),
        (CancelAt::DuringCleanup, [1, 0, 0, 0], 1),
    ] {
        let mut observations = Vec::new();
        for breakpoint in [false, true] {
            let mut session = super::support::session::new();
            assert!(session.vm_pause_handle().is_some());
            session
                .eval_request("started=0; finished=0; outer=0; tail=0; spin=False")
                .unwrap();
            if matches!(case, CancelAt::ExpiredDeadline) {
                session.set_eval_timeout(Some(Duration::from_millis(200)));
            }
            if matches!(case, CancelAt::DuringCleanup) {
                session.eval_request("spin=True").unwrap();
                let cancel = session.request_cancel_handle();
                session.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
                    move |_: &str| cancel.cancel(),
                )));
            }
            let pending = super::support::drive::start(&mut session,
                "WithCleanup[WithCleanup[InputString[\"x\"], (started++; Print[1]; If[spin, While[True, Null]]; finished++)], outer++]; tail++", breakpoint
            ).unwrap_err();
            assert!(
                matches!(&pending.error, SessionRequestError::InputRequired {request} if request.prompt=="x")
            );
            if matches!(case, CancelAt::ExpiredDeadline) {
                std::thread::sleep(Duration::from_millis(300));
            }
            session.request_cancel_handle().cancel();
            let retired = session
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
            assert_eq!(retired.termination, Some(EvalTerminationReason::Cancelled));
            let tags: Vec<_> = retired
                .messages
                .iter()
                .map(|m| format!("{}::{}", m.symbol, m.tag))
                .collect();
            if skipped == 0 {
                assert_eq!(tags, ["General::cancel"]);
            } else {
                assert_eq!(tags, ["WithCleanup::skipped", "General::cancel"]);
                assert_eq!(
                    retired.messages[0].text,
                    format!(
                        "Pending cleanups skipped because a host interrupt stopped the retirement: {skipped}."
                    )
                );
            }
            assert!(session.pending_input_request().is_none());
            assert!(
                session
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .is_none()
            );
            let state = session
                .eval_request("{started,finished,outer,tail}")
                .unwrap()
                .value;
            let Expr::Call { args, .. } = &state else {
                panic!("expected a list of cleanup counters");
            };
            assert_eq!(args.as_ref(), expected.map(Expr::small_integer));
            super::support::session::empty_queue(&mut session).unwrap();
            observations.push((pending, retired, state));
        }
        assert_eq!(observations[0], observations[1], "{case:?}");
        println!(
            "C3b retirement {case:?} effects={expected:?} skipped={skipped} direct/breakpoint PASS"
        );
    }
}

#[test]
fn input_inside_retiring_cleanup_retires_the_nested_owner_first() {
    use rum_core::{Atom, Expr, Symbol};
    use rum_runtime::{EvalTerminationReason, Session};
    let mut observations = Vec::new();
    for breakpoint in [false, true] {
        let mut session = Session::new();
        assert!(session.vm_pause_handle().is_some());
        rum_stdlib::install_core(&mut session);
        session.eval_request("order={};tail=0").unwrap();
        let source = r#"WithCleanup[WithCleanup[InputString["body"], WithCleanup[(AppendTo[order,1];InputString["cleanup"];tail++),AppendTo[order,2]]], AppendTo[order,3]]"#;
        let initial = super::support::drive::start(&mut session, source, breakpoint).unwrap_err();
        session.request_cancel_handle().cancel();
        let retired = session
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(retired.termination, Some(EvalTerminationReason::Cancelled));
        assert!(session.pending_input_request().is_none());
        let projected = session.eval_request("AppendTo[order,tail]").unwrap().value;
        assert_eq!(
            projected,
            Expr::call(
                Expr::Atom(Atom::Symbol(Symbol::system("List"))),
                [1, 2, 3, 0].map(Expr::small_integer).to_vec()
            )
        );
        super::support::session::empty_queue(&mut session).unwrap();
        observations.push((initial, retired, projected));
    }
    assert_eq!(observations[0], observations[1]);
    println!("C3b retirement cleanup-input order=[1, 2, 3] tail=0 direct/breakpoint PASS");
}

#[test]
fn unsupported_scope_body_is_reported_after_restoring_the_caller() {
    use rum_runtime::{Session, SessionRequestError};
    let mut session = Session::new_suspension_vm();
    rum_stdlib::install_core(&mut session);
    for (body, expected, seen) in [
        ("Factorial[x]", Some("{1,2,6}"), 0),
        ("Scan[Function[y,y],{x},{1}]", Some("{Null,Null,Null}"), 0),
        (
            "Scan[Function[y,seen=10*seen+y],{x},{1}]",
            Some("{Null,Null,Null}"),
            123,
        ),
        (
            "Scan[Function[y,(seen=10*seen+y; Slot[17])],{x},{1}]",
            None,
            1,
        ),
    ] {
        session.eval_request("x=13; hits=0; seen=0").unwrap();
        let source = format!(
            r#"EvaluationData[WithCleanup[Block[{{x=5}},Table[{body},{{x,3}}]],hits++],"Result"]"#
        );
        let result = session.eval_request(&source);
        if let Some(expected) = expected {
            let done = result.unwrap();
            assert_eq!(done.value, session.lower_text(expected).unwrap());
            assert!(done.messages.is_empty());
        } else {
            let failure = result.unwrap_err();
            assert!(
                matches!(&failure.error, SessionRequestError::Other { message }
                    if message.contains("unbound function slot")),
                "{:?}",
                failure.error
            );
        }
        assert_eq!(
            session.eval_request("seen").unwrap().value,
            rum_core::Expr::small_integer(seen)
        );
        assert_eq!(
            session.eval_request("x+hits").unwrap().value,
            rum_core::Expr::small_integer(14)
        );
        assert_eq!(
            session.eval_request("hits").unwrap().value,
            rum_core::Expr::small_integer(1)
        );
    }
}

#[test]
fn catch_evaluates_computed_tag_forms_after_the_throw() {
    use rum_runtime::Session;
    let mut outcomes = Vec::new();
    for breakpoint in [false, true] {
        let mut session = Session::new();
        assert!(session.vm_pause_handle().is_some());
        rum_stdlib::install_core(&mut session);
        let source = r#"Catch[Throw[73,"match"],(InputString["form"]; "match")]"#;
        let pause = super::support::drive::start(&mut session, source, breakpoint).unwrap_err();
        assert_eq!(session.pending_input_request().unwrap().prompt, "form");
        let reply = session.resume_eval_request_with_input("ignored").unwrap();
        assert_eq!(reply.value, rum_core::Expr::small_integer(73));
        outcomes.push((pause, reply));
    }
    assert_eq!(outcomes[0], outcomes[1]);
}

#[test]
fn trace_collects_calls_compiled_before_capture() {
    use rum_runtime::Session;
    let source = "f[t_]:=t+1;f[7];Trace[f[2]]";
    let mut observations = Vec::new();
    for breakpoint in [false, true] {
        let mut session = Session::new();
        assert!(session.vm_pause_handle().is_some());
        rum_stdlib::install_core(&mut session);
        observations.push(super::support::drive::start(&mut session, source, breakpoint).unwrap());
    }
    // A call compiled before capture must still emit both the held call
    // and its inner reduction. Two empty traces would also agree.
    for out in &observations {
        assert_eq!(
            out.value.to_string(),
            "List[Hold[f[2]], List[Hold[Plus[2, 1]], Hold[3]], Hold[3]]"
        );
        assert_eq!(out.termination, None);
        assert!(out.messages.is_empty() && out.prints.is_empty() && out.trace.is_empty());
    }
    assert_eq!(
        observations[0], observations[1],
        "direct {} / breakpoint {}",
        observations[0].value, observations[1].value
    );
}

// Keep the input stop, cancellation ticket and first resumed output fixed
// across breakpoint delivery modes. LazyDrop pulls the source without
// collecting a list. Each pull is native work without a guest callback.
#[test]
fn long_native_pulls_observe_cancellation_after_the_same_input() {
    use rum_core::Expr;
    use rum_runtime::{EvalTerminationReason, kernel_api::ClosurePrintSink};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    for breakpoint in [false, true] {
        let mut s = super::support::session::new();
        assert!(s.vm_pause_handle().is_some());
        let mut limits = s.resource_limits();
        limits.iteration_work_limit = 10_000_000;
        s.set_resource_limits(limits);
        for count in [128, 9_000_000] {
            let src = format!(
                r#"tail=0; InputString["gate"]; Print["pull"]; result=First[LazyDrop[LazyRange[1,1],{count}]]; tail=1; result"#
            );
            let ticket = s.accept_cancellable_request().unwrap();
            let cancel = ticket.cancel_handle();
            let (sender, receiver) = mpsc::channel();
            s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
                move |line| sender.send(line.to_string()).unwrap(),
            )));
            if breakpoint {
                s.vm_pause_handle().unwrap().request_pause();
            }
            let entry = s.eval_accepted_request(ticket, &src);
            let pending =
                super::support::drive::after_entry(&mut s, entry, breakpoint).unwrap_err();
            assert_eq!(s.pending_input_request().unwrap().prompt, "gate");
            assert!(pending.prints.is_empty() && receiver.try_recv().is_err());
            let (out, elapsed) = std::thread::scope(|scope| {
                let worker = scope.spawn(move || {
                    assert_eq!(
                        receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
                        "pull"
                    );
                    if count == 128 {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                    let start = Instant::now();
                    cancel.cancel();
                    Some(start)
                });
                let result = s.resume_eval_request_with_input("run").unwrap();
                let end = Instant::now();
                (
                    result,
                    worker
                        .join()
                        .unwrap()
                        .map(|start| end.checked_duration_since(start).unwrap()),
                )
            });
            s.clear_print_sink();
            assert!(s.pending_input_request().is_none());
            let tail = s.eval_request("tail").unwrap().value;
            if count == 128 {
                assert_eq!(out.termination, None);
                assert_eq!(out.value, Expr::small_integer(129));
                assert_eq!(tail, Expr::small_integer(1));
            } else {
                assert_eq!(out.termination, Some(EvalTerminationReason::Cancelled));
                assert_eq!(tail, Expr::small_integer(0));
                let elapsed = elapsed.unwrap();
                println!(
                    "native pulls breakpoint={breakpoint} gate=pull tail=0 cancel_latency={elapsed:?}"
                );
                assert!(
                    elapsed < Duration::from_secs(1),
                    "cancel observation took {elapsed:?}"
                );
            }
        }
    }
}
