//! Lifecycle controls: the eliminated prefix, suspension resume, an unarmed
//! prefix meeting a constrained child, and plain host requests.
use super::*;

#[test]
fn an_invalid_last_index_never_materializes_the_eliminated_prefix() {
    let text = "x".repeat(4096);
    let body = format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{2}}}}]"#);
    let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
    let mut plain = legacy_extract();
    let expected = plain.eval_request(&input).unwrap();
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &input);
    let out = out.unwrap();
    assert_eq!(out, expected);
    println!(
        "PILOT-SHADOW {:?}",
        pilot.accounting_shadow().map(|s| s.snapshot())
    );
    // The armed companion ran exactly once and never admitted anything: the
    // eliminated prefix was never reserved, projected or materialized.
    let shadow = pilot.accounting_shadow().unwrap().snapshot();
    assert_eq!((shadow.callbacks, shadow.walker_fallbacks), (1, 0));
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Admit { .. }))
    );
    // The pilot's invocation attempts and abandons an empty prefix; the
    // residual's later re-evaluation runs outside the armed interval with
    // the original algorithm and no admission.
    let mut invocations = 0;
    let mut piloted = 0;
    let mut legacy = 0;
    let mut len = 0;
    let mut changed = false;
    let mut abandon: Option<State> = None;
    for event in &log.events {
        match event.action {
            Action::Open => {
                invocations += 1;
                len = 0;
                changed = false;
                abandon = None;
            }
            Action::Attempt { before, .. } => {
                assert_eq!(before.len, len, "unobserved change");
            }
            Action::Changed(state) => {
                changed = true;
                len = state.len;
            }
            Action::Abandon(state) => abandon = Some(state),
            Action::Release => {
                if changed {
                    legacy += 1;
                } else {
                    piloted += 1;
                    assert_eq!(abandon, Some(State::default()));
                }
            }
            _ => (),
        }
    }
    assert_eq!(invocations, 2);
    assert_eq!((piloted, legacy), (1, 1));
    assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
    assert_eq!(log.waiting, None);
}

#[test]
fn a_suspended_source_argument_resumes_into_the_accounted_path() {
    let body = r#"Extract[{InputString["same"]},{{1},{1}}]"#;
    let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &input);
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    assert!(log.waiting.is_some());
    assert_eq!(
        coverage(&log.events, Place::Extract),
        Err(Gap::MissingAttempt)
    );
    let token = log.waiting.unwrap();
    let (out, log) = log.resume(&mut pilot, token, "abc");
    let out = out.unwrap();
    let Expr::Call { args, .. } = &out.value else {
        panic!("expected list result")
    };
    assert_eq!(args.as_slice(), [Expr::string("abc"), Expr::string("abc")]);
    assert!(out.messages.is_empty());
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    assert_eq!(log.waiting, None);

    // A stale binding after reinstallation never borrows the pilot.
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &input);
    assert!(matches!(
        out.unwrap_err().error,
        SessionRequestError::InputRequired { .. }
    ));
    let token = log.waiting.unwrap();
    let name = Symbol::system("Extract");
    let spec = pilot.builtin_dispatch_spec_for_symbol(&name).unwrap();
    pilot.register_vm_fixture(spec);
    let (out, stale) = log.resume(&mut pilot, token, "abc");
    assert!(
        matches!(out.unwrap_err().error, SessionRequestError::Other { message }
        if message == "suspension VM: stale VM binding for Extract")
    );
    assert!(
        !stale
            .events
            .iter()
            .any(|e| matches!(e.action, Action::Admit { .. }))
    );
}

#[test]
fn an_unarmed_prefix_meets_a_constrained_child_without_borrowed_credit() {
    let text = "x".repeat(4096);
    // The outer Extract runs with no active limit; its single source element
    // is a constrained child that arms inside it.
    let body = |limit: usize| {
        let child = format!(r#"Extract[{{"{text}"}},{{{{1}}}}]"#);
        let constrained = format!("MemoryConstrained[{child},{limit},blocked]");
        let mut body = String::from("Extract[{");
        body.push_str(&constrained);
        body.push_str("},{{1},{1}}]");
        body
    };
    // Learn the child's own admission boundary from a generous run.
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &body(HIGH));
    let out = out.unwrap();
    let Expr::Call { args, .. } = &out.value else {
        panic!("expected list result")
    };
    assert_eq!(args.len(), 2);
    let admissions = admitted(&log);
    assert_eq!(admissions.len(), 5, "the armed child is the only owner");
    let (baseline, reserve) = (admissions[0].0, admissions[0].2);
    // One byte below the child's reserve the pilot itself refuses; the
    // unarmed outer prefix lends no credit and keeps today's shape.
    let limit = baseline + reserve - 1;
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &body(limit));
    let out = out.unwrap();
    assert_eq!(out.value, pilot.lower_text("{blocked, blocked}").unwrap());
    assert!(out.messages.is_empty());
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Admit { .. }))
    );
    assert!(log.events.iter().any(
        |e| matches!(e.action, Action::Project { bytes, limit: Some(active) }
            if bytes == reserve && active == limit)
    ));
    // The child refused before any attempt; the outer owner's attempts run
    // without admission, exactly like today.
    assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
    assert_eq!(pilot.retention_snapshot(), None);
    assert_eq!(pilot.active_memory_limit(), None);
    assert_eq!(log.waiting, None);
}

#[test]
fn a_plain_host_request_runs_the_companion_without_observation() {
    let text = "x".repeat(4096);
    let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(4));
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
    let mut plain = legacy_extract();
    let mut pilot = accounted();
    for limit in [HIGH, 1] {
        let expected = plain.eval_request(&input(limit)).unwrap();
        let out = pilot.eval_request(&input(limit)).unwrap();
        assert_eq!(out.value, expected.value);
        assert_eq!(out.messages, expected.messages);
    }
    assert_eq!(pilot.retention_snapshot(), None);
    assert_eq!(pilot.active_memory_limit(), None);
}
