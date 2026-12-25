use super::{
    calibration::fixture,
    check::{Gap, coverage},
    record::{self, Recording},
    *,
};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    AbandonmentContext, Capability, CapabilityPolicy, EvalError, FrameAbandon, FrameAbandonAction,
    FrameAction, SessionRequestError, SuspensionFrame, system_expr,
};
use std::sync::Arc;

#[derive(rum_derive::FrameRootTrace)]
struct AfterInput {
    ticket: Option<record::Ticket>,
    again: bool,
}

impl FrameAbandon for AfterInput {
    fn abandon(self: Arc<Self>, _: &mut AbandonmentContext<'_>) -> FrameAbandonAction {
        FrameAbandonAction::Discard
    }
}

impl SuspensionFrame for AfterInput {
    fn resume(self: Arc<Self>, s: &mut Session, result: Result<Expr, EvalError>) -> FrameAction {
        let _resumed = record::reenter(s, self.ticket);
        // Even an immediately replayed ticket must not issue a second Resume.
        let _replay = record::reenter(s, self.ticket);
        FrameAction::complete(result.and_then(|reply| {
            if self.again {
                input(s, false)
            } else {
                let _owner = owner(s, Place::Fixture);
                let _op = begin(s, Phase::Repeat);
                if reply == Expr::string("fresh") {
                    s.enforce_active_memory_limit_for_projected_bytes(4096)?;
                }
                repeat(s, 1);
                let value = Expr::call(system_expr("List"), vec![reply]);
                published(s, &value);
                Ok(value)
            }
        }))
    }
}

fn input(s: &mut Session, again: bool) -> Result<Expr, EvalError> {
    let result = s.evaluate(Expr::call(
        system_expr("InputString"),
        vec![Expr::string("same")],
    ));
    if matches!(result, Err(EvalError::InputRequired { .. })) {
        let ticket = record::suspend(s);
        s.insert_suspension_frame(AfterInput { ticket, again });
    }
    result
}

fn waiting() -> (Session, Recording) {
    let mut s = fixture(|s, _, _| {
        {
            let _owner = owner(s, Place::Fixture);
            let _op = begin(s, Phase::Repeat);
            s.enforce_active_memory_limit_for_projected_bytes(4096)?;
        }
        input(s, true)
    });
    let (out, log) = observe(&mut s, "MemoryConstrained[GrowthFixture[],4194304,blocked]");
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    (s, log)
}

#[test]
fn two_identical_prompts_keep_one_invocation_and_consume_each_ticket_once() {
    let (mut s, log) = waiting();
    let (mut other, foreign) = waiting();
    let first = log.waiting.unwrap();
    assert!(log.matches(&s, first));
    assert!(!log.matches(&other, first));
    assert!(!foreign.matches(&other, first));
    let (out, log) = log.resume(&mut s, first, "a");
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    let second = log.waiting.unwrap();
    assert_ne!(first, second);
    assert!(!log.matches(&s, first));
    assert!(log.matches(&s, second));
    let (out, log) = log.resume(&mut s, second, "b");
    assert_eq!(out.unwrap().value, s.lower_text(r#"{"b"}"#).unwrap());
    // The successful 4096-byte projection before the first prompt is stale.
    assert!(
        log.events
            .iter()
            .any(|e| e.key.segment == 0 && matches!(e.action, Action::Admit { bytes: 4096, .. }))
    );
    assert_eq!(coverage(&log.events, Place::Fixture), Err(Gap::Skipped));
    assert_eq!(log.waiting, None);
    assert!(!log.matches(&s, second));
    let mut steps = vec![];
    let original = log
        .events
        .iter()
        .find(|e| e.action == Action::Suspend)
        .unwrap()
        .key;
    for e in log
        .events
        .iter()
        .filter(|e| matches!(e.action, Action::Suspend | Action::Resume))
    {
        assert_eq!(
            Key {
                segment: 0,
                ..e.key
            },
            original
        );
        steps.push((e.key.segment, e.action));
    }
    assert_eq!(
        steps,
        [
            (0, Action::Suspend),
            (1, Action::Resume),
            (1, Action::Suspend),
            (2, Action::Resume)
        ]
    );

    // Wrong subscription, genuine reply. Only observation is detached.
    let (out, stale) = foreign.resume(&mut other, first, "c");
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    assert!(!stale.events.iter().any(|e| e.action == Action::Resume));
    assert_eq!(
        other.resume_eval_request_with_input("d").unwrap().value,
        other.lower_text(r#"{"d"}"#).unwrap()
    );
}

#[test]
fn only_a_fresh_admission_on_the_matching_wake_covers_the_reply() {
    for replay in [false, true] {
        let (mut s, log) = waiting();
        let first = log.waiting.unwrap();
        let (out, log) = log.resume(&mut s, first, "a");
        assert!(matches!(
            out.unwrap_err().error,
            SessionRequestError::InputRequired { .. }
        ));
        let token = if replay { first } else { log.waiting.unwrap() };
        let (out, log) = log.resume(&mut s, token, "fresh");
        assert_eq!(out.unwrap().value, s.lower_text(r#"{"fresh"}"#).unwrap());
        if replay {
            assert!(!log.events.iter().any(|e| e.action == Action::Resume));
            assert_eq!(
                coverage(&log.events, Place::Fixture),
                Err(Gap::MissingAttempt)
            );
        } else {
            assert_eq!(coverage(&log.events, Place::Fixture), Ok(()));
        }
    }
}

#[test]
fn identical_reinstallation_cannot_reuse_a_waiting_binding_or_grant_a_route() {
    let mut s = Session::new();
    let name = Symbol::system("Extract");
    let spec = s.builtin_dispatch_spec_for_symbol(&name).unwrap();
    let (out, log) = observe(&mut s, r#"Extract[{InputString["same"]},{{1}}]"#);
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    let token = log.waiting.unwrap();
    assert!(log.matches(&s, token));
    s.register_vm_fixture(spec);
    assert!(!log.matches(&s, token));
    let (out, stale) = log.resume(&mut s, token, "late");
    assert!(
        matches!(out.unwrap_err().error, SessionRequestError::Other { message }
        if message == "suspension VM: stale VM binding for Extract")
    );
    assert!(!stale.events.iter().any(|e| e.key.name == name));
    let (out, fresh) = observe(&mut s, "Extract[{7},{{1}}]");
    assert_eq!(out.unwrap().value, s.lower_text("{7}").unwrap());
    assert!(
        fresh
            .events
            .iter()
            .any(|e| e.key.name == name && e.action == Action::Open)
    );
}

#[test]
fn subscription_cannot_authorize_a_denied_extraction() {
    let denied = || {
        let mut s = Session::new();
        let spec = s
            .builtin_dispatch_spec_for_symbol(&Symbol::system("Extract"))
            .unwrap();
        s.register_vm_fixture(spec.with_capability(Capability::FileRead));
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
        s
    };
    let body = "Extract[{7},{{1}}]";
    let expected = denied().eval_request(body).unwrap();
    assert_eq!(expected.value, system_expr("$Failed"));
    assert!(!expected.messages.is_empty());
    let (out, log) = observe(&mut denied(), body);
    assert_eq!(out.unwrap(), expected);
    assert!(
        !log.events
            .iter()
            .any(|e| e.key.name == Symbol::system("Extract"))
    );
}

#[test]
fn nested_calls_and_siblings_have_distinct_keys_and_do_not_leak_across_requests() {
    let mut s = fixture(|s, _, _| {
        let _owner = owner(s, Place::Fixture);
        let _op = begin(s, Phase::Checkpoint);
        let child = s.lower_text("Extract[{7},{{1}}]")?;
        s.evaluate(child.clone())?;
        // A foreign Session within exactly the same dynamic scope.
        Session::new().evaluate(child.clone())?;
        s.evaluate(child)
    });
    let mut previous = None;
    for _ in 0..2 {
        let (out, log) = observe(&mut s, "GrowthFixture[]");
        assert_eq!(out.unwrap().value, s.lower_text("{7}").unwrap());
        let keys: Vec<_> = log
            .events
            .iter()
            .filter(|e| e.action == Action::Open)
            .map(|e| e.key)
            .collect();
        assert_eq!(keys.len(), 3);
        let parent = keys[0];
        assert_ne!(previous, Some(parent.request));
        previous = Some(parent.request);
        assert_ne!(keys[1].call, keys[2].call);
        for child in &keys[1..] {
            assert_eq!(child.parent, Some(parent.call));
            assert_eq!(child.request, parent.request);
            assert_eq!(child.name, Symbol::system("Extract"));
            assert!(child.generation.is_some());
        }
    }
}

#[test]
fn a_rejected_request_cannot_claim_another_requests_pending_input() {
    let (mut s, log) = waiting();
    let original = log.waiting.unwrap();
    let (out, rejected) = observe(&mut s, "GrowthFixture[]");
    assert!(
        matches!(out.unwrap_err().error, SessionRequestError::Other { message }
        if message.contains("waiting for host input"))
    );
    assert!(log.matches(&s, original));
    assert!(rejected.events.is_empty());
    assert_eq!(rejected.waiting, None);
}
