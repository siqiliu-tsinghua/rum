use super::common::successful_eval;
use crate::{
    ClosurePrintSink, HostConfig, HostEvalOutcome, HostEvalSuccess, HostResourceLimits,
    HostSession, HostTerminationReason,
};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn latency_session(legacy: bool) -> HostSession {
    let limits = HostResourceLimits {
        iteration_work_limit: 50_000_000,
        evaluation_pass_limit: 50_000_000,
        ..HostResourceLimits::default()
    };
    let builder =
        HostSession::builder().with_config(HostConfig::default().with_resource_limits(limits));
    if legacy {
        builder.build_legacy_for_test()
    } else {
        builder.build()
    }
}

fn sample(legacy: bool, source: &str) -> (Duration, HostEvalSuccess) {
    let mut host = latency_session(legacy);
    let (tx, rx) = mpsc::sync_channel(0);
    host.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |line| {
        assert_eq!(line, "ready");
        tx.send(()).unwrap();
    }));
    // Reserve the generation before admission, then use its handle
    // after the same request has resumed into the operation under test.
    let cancel = host.cancel_handle();
    assert!(
        matches!(host.eval(source), HostEvalOutcome::InputRequired(wait) if wait.request.prompt == "gate")
    );
    let canceller = std::thread::spawn(move || {
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // Allow native work to enter its loop after the rendezvous.
        std::thread::sleep(Duration::from_millis(10));
        let at = Instant::now();
        cancel.cancel();
        at
    });
    let result = host.resume_with_input("go");
    let end = Instant::now();
    let latency = end
        .checked_duration_since(canceller.join().unwrap())
        .unwrap();
    let done = successful_eval(result);
    assert_eq!(done.termination, Some(HostTerminationReason::Cancelled));
    assert_eq!(done.value.text, r#"TerminatedEvaluation["Cancelled"]"#);
    assert!(
        done.messages
            .iter()
            .any(|m| m.symbol == "General" && m.tag == "cancel")
    );
    assert!(host.pending_input_request().is_none());
    host.clear_print_sink();
    let next = successful_eval(host.eval("{tail,10+1}"));
    assert!(next.termination.is_none() && next.messages.is_empty());
    assert_eq!(next.value.text, "List[0, 11]");
    (latency, done)
}

#[test]
fn interrupt_latency_on_long_operations_after_readiness() {
    // Identify both factories on disposable hosts. Exporting a pause handle
    // on the measured sessions would change the VM's dispatch path.
    for legacy in [true, false] {
        assert_eq!(
            latency_session(legacy)
                .runtime_for_test()
                .vm_pause_handle()
                .is_none(),
            legacy
        );
    }
    // Keep the existing loop, rewrite and lazy-pull ceilings. For the
    // other cases record the whole delay, including any unpolled work.
    for (case, body, ceiling) in [
        // Pause sleeps through the full interval on the walker. Include
        // a cooperative poll after it on both arms, before the tail store.
        (
            "native-pause",
            r#"Print["ready"];Pause[2];Do[x=1,4096]"#,
            None,
        ),
        ("loop", r#"Print["ready"];Do[x=1,50000000]"#, Some(1)),
        (
            "rewrite",
            r#"Print["ready"];expr=0;Do[expr=expr /. n_Integer :> n+1,50000000];expr"#,
            Some(2),
        ),
        (
            "native-pulls",
            r#"Print["ready"];First[LazyDrop[LazyRange[1,1],9000000]]"#,
            Some(1),
        ),
        (
            "sort-cursor",
            r#"n=0;Sort[Range[4096],Function[{x,y},(n++;If[n==8,Print["ready"]];x<y)]]"#,
            None,
        ),
        (
            "nested-pulls",
            r#"Map[Function[x,If[x==2,Print["ready"];First[LazyDrop[LazyRange[1,1],9000000]],x]],{1,2,3}]"#,
            None,
        ),
    ] {
        let source = format!(r#"tail=0;InputString["gate"];{body};tail=1"#);
        let mut maxima = [Duration::ZERO; 2];
        for round in 1..=3 {
            let mut reference = None;
            for (index, arm) in ["walker", "default"].into_iter().enumerate() {
                let (latency, done) = sample(index == 0, &source);
                println!(
                    "interrupt {case} {arm} sample={round} ns={} termination=Cancelled General::cancel next=List[0,11]",
                    latency.as_nanos()
                );
                maxima[index] = maxima[index].max(latency);
                if let Some(seconds) = ceiling {
                    assert!(
                        latency < Duration::from_secs(seconds),
                        "{case} {arm}: {latency:?}"
                    );
                }
                if let Some(walker) = &reference {
                    assert_eq!(&done, walker, "{case}");
                } else {
                    reference = Some(done);
                }
            }
        }
        println!(
            "interrupt {case} max_ns walker={} default={}",
            maxima[0].as_nanos(),
            maxima[1].as_nanos()
        );
    }
}
