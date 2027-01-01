//! Exercise the real Build route. No accounting companion or alternate
//! evaluator is installed in the positive sessions here.
use super::{
    check::{Gap, coverage},
    plan::{Fault, Step},
    *,
};

const HIGH: usize = 8_388_608;
const REQUEST: &str = "MemoryConstrained[Extract[{42},{{1},{1},{1}}],8388608,blocked]";

#[test]
fn untouched_kernel_owns_the_plan_without_a_companion() {
    let text = "x".repeat(4096);
    let large = format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}]"#);
    for (body, expected) in [
        ("Extract[{42},{}]", vec![0, 75]),
        ("Extract[{42},{{1}}]", vec![24, 64, 96, 160, 171]),
        (
            &large,
            vec![72, 112, 152, 192, 288, 8544, 12640, 16736, 12651],
        ),
    ] {
        let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
        let mut legacy = legacy_extract();
        let (plain, old) = observe(&mut legacy, &input);
        assert!(
            old.events
                .iter()
                .any(|e| e.action == Action::Plan(Step::Parse))
        );
        assert!(
            !old.events
                .iter()
                .any(|e| matches!(e.action, Action::Admit { .. }))
        );
        let gap = if expected[0] == 0 {
            Gap::MissingAttempt
        } else {
            Gap::Skipped
        };
        assert_eq!(coverage(&old.events, Place::Extract), Err(gap));
        let mut s = Session::new();
        assert!(s.accounting_route.is_none());
        let (out, log) = observe(&mut s, &input);
        assert_eq!(out.unwrap(), plain.unwrap());
        let shadow = s.accounting_shadow().unwrap().snapshot();
        assert_eq!((shadow.callbacks, shadow.walker_fallbacks), (0, 1));
        let route = s.accounting_route.as_ref().unwrap();
        assert_eq!(route.adapters.capacity(), 0);
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
        assert!(
            !log.events
                .iter()
                .any(|e| e.action == Action::Plan(Step::Parse))
        );
        let mut base = None;
        let bytes: Vec<_> = log
            .events
            .iter()
            .filter_map(|e| match e.action {
                Action::Admit {
                    session,
                    retained,
                    bytes,
                    limit,
                } => {
                    assert_eq!(
                        (session, retained, limit),
                        (*base.get_or_insert(session), 0, HIGH)
                    );
                    Some(bytes)
                }
                _ => None,
            })
            .collect();
        assert_eq!(bytes, expected);
        println!(
            "stock S={} R=0 X={bytes:?} callbacks=0 fallbacks=1",
            base.unwrap()
        );
    }
}

#[test]
fn capacity_and_reservation_failure_dispose_without_using_the_grant() {
    for at in 0..=4 {
        for fault in [Fault::Excess, Fault::Failure] {
            let mut s = Session::new();
            let (out, log) = record::inject(&mut s, REQUEST, at, fault);
            let out = out.unwrap().unwrap();
            assert_eq!(out.value, s.lower_text("blocked").unwrap());
            assert!(out.messages.is_empty());
            assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
            let count = |f: fn(Action) -> bool| log.events.iter().filter(|e| f(e.action)).count();
            assert_eq!(
                count(|a| matches!(a, Action::Plan(Step::Discard(_)))),
                usize::from(matches!(fault, Fault::Excess))
            );
            assert_eq!(
                count(|a| a == Action::Plan(Step::Failed)),
                usize::from(matches!(fault, Fault::Failure))
            );
            assert_eq!(count(|a| matches!(a, Action::Admit { .. })), at + 1);
            assert_eq!(count(|a| matches!(a, Action::Abandon(_))), 1);
            assert_eq!(
                count(|a| matches!(a, Action::Transfer(_) | Action::Changed(_))),
                0
            );
            assert_eq!(s.active_memory_limit(), None);
            assert_eq!(s.retention_snapshot(), None);
            let (_, next) = observe(&mut s, REQUEST);
            assert_eq!(coverage(&next.events, Place::Extract), Ok(()));
        }
    }
}

#[test]
fn unwind_frees_unlinked_and_linked_singletons_once() {
    let mut s = Session::new();
    let rollback = s.capture_evaluation_rollback_snapshot();
    let (out, log) = record::inject(&mut s, REQUEST, 2, Fault::Unwind);
    let panic = out.unwrap_err();
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"unlinked Extract buffer")
    );
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    assert_eq!(
        log.events
            .iter()
            .filter(|e| matches!(e.action, Action::Plan(Step::Released(_))))
            .count(),
        3
    );
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Transfer(_)))
    );
    assert!(log.stack.is_empty());
    s.restore_evaluation_rollback_snapshot(rollback);
    assert_eq!(s.active_memory_limit(), None);
    assert_eq!(s.retention_snapshot(), None);
}

#[test]
fn cancellation_after_an_inner_reserve_stops_before_the_next_grant() {
    let mut s = Session::new();
    let _ticket = s.request_cancel_handle();
    let (out, log) = record::inject(&mut s, REQUEST, 2, Fault::Cancel);
    let out = out.unwrap().unwrap();
    assert_eq!(
        out.termination,
        Some(crate::runtime::EvalTerminationReason::Cancelled)
    );
    assert_eq!(
        out.value,
        Expr::call(
            crate::runtime::system_expr("TerminatedEvaluation"),
            vec![Expr::string("Cancelled")]
        )
    );
    assert_eq!(out.messages.len(), 1);
    let message = &out.messages[0];
    assert_eq!(
        (
            message.symbol.as_str(),
            message.tag.as_str(),
            message.text.as_str()
        ),
        ("General", "cancel", "evaluation cancelled by host")
    );
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    assert_eq!(
        log.events
            .iter()
            .filter(|e| matches!(e.action, Action::Admit { .. }))
            .count(),
        3
    );
    assert_eq!(s.active_memory_limit(), None);
    assert_eq!(s.retention_snapshot(), None);
}

mod dispatch;
mod handoff;
mod limits;
mod observer;
mod recovery;
mod resume;
mod shapes;
