//! Compare the parked report oracle with actual headroom inside the wake.
use super::*;
use crate::runtime::debug_tools::resources::{
    MemoryOwner,
    occurrence::{Bytes, session_breakdown},
};

fn read_report(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    assert!(s.pending_request.is_none());
    assert_eq!(s.walked_memory_owner_bytes(MemoryOwner::PendingRequest), 0);
    let route = s.accounting_route.as_ref().unwrap();
    assert_eq!(route.active_reports().count(), 1);
    let limit = s.active_memory_limit().unwrap();
    let used = s.checkpoint_memory_proxy_bytes().unwrap();
    let retained = s.retained_admission_bytes().unwrap();
    let exact = limit - used - retained;
    s.enforce_active_memory_limit_for_projected_bytes(exact)?;
    assert!(matches!(
        s.enforce_active_memory_limit_for_projected_bytes(exact + 1),
        Err(EvalError::MemoryConstraintExceeded { limit: rejected }) if rejected == limit
    ));
    eprintln!(
        "S={used} R={retained} L={limit} fits={exact} ledger={:?}",
        s.retention_snapshot()
    );
    Ok(Expr::integer(BigInt::from(retained)))
}

#[test]
fn plain_report_transfers_backing_once_even_without_the_original_log() {
    for host_limit in [false, true] {
        let mut s = session_with_test_control_builtins();
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "ReadReport",
            "Read admission-only bytes.",
            read_report,
            MemoryGrowthContract::Delegated,
        ));
        s.resource_limits.eval_memory_limit = host_limit.then_some(1_000_000);
        let first = s
            .eval_request(
                r#"Print["x"]; Message[General::stop]; InputString["one"];
                InputString["two"]; MemoryConstrained[ReadReport[], 1000000, blocked]"#,
            )
            .unwrap_err();
        assert_eq!(s.take_prints(), ["x"]);
        assert_eq!(s.take_messages(), first.messages);
        let second = s.resume_eval_request_with_input("a").unwrap_err();
        assert_eq!(first.prints, second.prints);
        assert_eq!(first.messages, second.messages);
        assert_eq!(second.messages[0].tag, "stop");
        assert_eq!(second.prints, ["x"]);
        assert_eq!(s.retention_snapshot(), None);
        assert_eq!(s.retained_admission_bytes(), Some(0));
        let Bytes::Exact(parked) = session_breakdown(&s).field("pending_request") else {
            panic!("parked report overflow")
        };
        let expected = parked - size_of::<PendingRequest>();
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingRequest),
            parked
        );
        let done = s.resume_eval_request_with_input("b").unwrap();
        assert_eq!(done.prints, second.prints);
        assert_eq!(done.messages, second.messages);
        assert_eq!(
            done.value,
            Expr::integer(BigInt::from(expected)),
            "plain report bytes"
        );
        assert_eq!(s.retained_admission_bytes(), Some(0));
        assert_eq!(s.retention_snapshot(), None);
    }
}

#[test]
fn unarmed_report_unwinds_and_empty_wake_skips_the_bridge() {
    struct PanicReply;
    impl From<PanicReply> for String {
        fn from(_: PanicReply) -> Self {
            panic!("input conversion")
        }
    }
    for (source, printed) in [
        (r#"InputString["one"]"#, false),
        (r#"Print["x"]; InputString["one"]"#, true),
    ] {
        let mut s = session_with_test_control_builtins();
        let wait = s.eval_request(source).unwrap_err();
        assert!(matches!(
            wait.error,
            SessionRequestError::InputRequired { .. }
        ));
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.resume_eval_request_with_input(PanicReply)
        }))
        .unwrap_err();
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"input conversion"));
        let route = s.accounting_route.as_ref();
        assert_eq!(route.is_some_and(|r| r.prefixes.capacity() > 0), printed);
        assert!(route.is_none_or(|r| r.prefixes.is_empty()));
        assert_eq!(s.retention_snapshot(), None);
        assert_eq!(s.retained_admission_bytes(), Some(0));
    }
}

fn trace_marker() -> Expr {
    Expr::string("only in the published trace")
}

fn marker_roots(s: &Session) -> usize {
    let marker = trace_marker();
    let mut count = 0;
    s.for_each_root_expr(&mut |expr| count += usize::from(expr == &marker));
    count
}

#[test]
fn report_trace_survives_wake_until_publication_in_both_modes() {
    for ordered in [true, false] {
        let mut s = session_with_test_control_builtins();
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "RecordTrace",
            "Publish a distinctive root without enabling other traces.",
            |s, _, _| {
                s.push_accounted_trace_events(
                    TraceEvent::EvaluationPass {
                        before: trace_marker(),
                        after: Expr::small_integer(0),
                    },
                    0,
                );
                Ok(system_expr("Null"))
            },
            MemoryGrowthContract::Delegated,
        ));
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "InspectTrace",
            "The cumulative trace must remain a root while the VM runs.",
            |s, head, args| {
                assert_eq!(marker_roots(s), 1, "published trace root during wake");
                read_report(s, head, args)
            },
            MemoryGrowthContract::Delegated,
        ));
        let source = r#"RecordTrace[]; InputString["one"]; MemoryConstrained[InspectTrace[],1000000,blocked]"#;
        let wait = if ordered {
            s.eval_ordered_request(source).into_outcome()
        } else {
            s.eval_request(source)
        }
        .unwrap_err();
        assert_eq!(s.take_trace(), wait.trace);
        assert_eq!(marker_roots(&s), 1);
        let parked = session_breakdown(&s)
            .field("pending_request")
            .ceiling_bytes();
        let expected = parked
            - size_of::<PendingRequest>()
            - usize::from(ordered) * size_of::<PendingReport>();
        let done = if ordered {
            s.resume_eval_ordered_request_with_input("a").into_outcome()
        } else {
            s.resume_eval_request_with_input("a")
        }
        .unwrap();
        assert_eq!(done.value, Expr::integer(BigInt::from(expected)));
        assert_eq!(done.trace, wait.trace);
        assert_eq!(marker_roots(&s), 0);
        assert_eq!(s.retained_admission_bytes(), Some(0));
    }
}

#[test]
fn active_report_charges_its_box_in_s_and_even_empty_spare_slots_in_r() {
    use crate::runtime::accounting_mode::{ActivePrefix, ActiveReport};
    let mut s = Session::empty();
    s.current_memory_limit = Some(1_000_000);
    s.note_accounting_arm();
    let before = s.checkpoint_memory_proxy_bytes().unwrap();
    let mut report = ReportedOutput::at(s.output_mark());
    report.prints.reserve_exact(3);
    let spare = report.prints.capacity() * size_of::<String>();
    let (_, live) = s
        .with_active_report(report, None, |s| {
            assert_eq!(s.retained_admission_bytes(), Some(spare));
            s.checkpoint_memory_proxy_bytes().unwrap()
        })
        .unwrap();
    let after = s.checkpoint_memory_proxy_bytes().unwrap();
    let capacity = s.accounting_route.as_ref().unwrap().prefixes.capacity();
    assert_eq!(live - after, size_of::<ActiveReport>());
    assert_eq!(after - before, capacity * size_of::<ActivePrefix>());
    assert_eq!(s.retained_admission_bytes(), Some(0));
}
