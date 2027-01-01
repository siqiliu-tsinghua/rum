//! Companion routing and attestation controls: pending shapes, re-registration,
//! replaced handlers, capability denial and raw pointer calls.
use super::*;

#[test]
fn pending_shapes_keep_the_original_algorithm_under_the_companion() {
    let bodies = [
        r#"Extract[{"abc"},{{1}},Hold]"#,
        r#"Extract[{"abc"},{{All}}]"#,
        r#"Extract[{"abc"},{{0}}]"#,
        r#"Extract[{"abc","def"},{{1,2}}]"#,
        r#"Extract[f["a","b"],{{1}}]"#,
        r#"Extract[{"abc"},{1}]"#,
    ];
    for body in bodies {
        let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
        let mut plain = legacy_extract();
        let expected = plain.eval_request(&input).unwrap();
        let mut pilot = accounted();
        let (out, log) = observe(&mut pilot, &input);
        let out = out.unwrap();
        assert_eq!(out, expected, "{body}");
        assert!(
            !log.events
                .iter()
                .any(|e| matches!(e.action, Action::Admit { .. })),
            "{body}"
        );
    }
}

#[test]
fn a_plain_reregistration_removes_the_companion() {
    let text = "x".repeat(4096);
    let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(3));
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
    let mut plain = legacy_extract();
    let expected = plain.eval_request(&input(HIGH)).unwrap();
    let mut pilot = accounted();
    let name = Symbol::system("Extract");
    let spec = pilot.builtin_dispatch_spec_for_symbol(&name).unwrap();
    pilot.register_vm_fixture(spec);
    let (out, log) = observe(&mut pilot, &input(HIGH));
    let out = out.unwrap();
    assert_eq!(out, expected);
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Admit { .. }))
    );
    assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
}

#[test]
fn a_replaced_handler_is_never_hijacked_by_the_companion() {
    fn replacement(_: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
        Ok(Expr::string("replaced"))
    }
    let body = r#"Extract[{"abc"},{{1},{1}}]"#;
    let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
    let mut pilot = accounted();
    let name = Symbol::system("Extract");
    let mut spec = pilot.builtin_dispatch_spec_for_symbol(&name).unwrap();
    spec.handler = Some(replacement as BuiltinFn);
    pilot.register_vm_fixture(spec);
    let (out, log) = observe(&mut pilot, &input);
    let out = out.unwrap();
    assert_eq!(out.value, Expr::string("replaced"));
    assert!(out.messages.is_empty());
    assert!(
        !log.events
            .iter()
            .any(|e| e.key.name == name && matches!(e.action, Action::Admit { .. }))
    );
}

#[test]
fn a_denied_capability_never_reaches_the_companion() {
    let denied = || {
        let mut session = accounted();
        let name = Symbol::system("Extract");
        let spec = session.builtin_dispatch_spec_for_symbol(&name).unwrap();
        session.register_vm_fixture(spec.with_capability(Capability::FileRead));
        session.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
        session
    };
    let body = r#"Extract[{"abc"},{{1},{1}}]"#;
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
fn a_direct_function_pointer_call_stays_outside_the_companion() {
    let mut pilot = accounted();
    pilot.register_builtin(BuiltinSpec::ordinary(
        "DirectProbe",
        "raw handler pointer call",
        |session, _, _| {
            let name = Symbol::system("Extract");
            let handler = session
                .builtin_dispatch_spec_for_symbol(&name)
                .unwrap()
                .handler
                .unwrap();
            let call = session.lower_text(r#"Extract[{"abc"},{{1},{1}}]"#)?;
            let Expr::Call { head, args } = call else {
                panic!("lowered extract call")
            };
            handler(session, &head, &args)
        },
        MemoryGrowthContract::Delegated,
    ));
    let input = "MemoryConstrained[DirectProbe[],8388608,blocked]";
    let (out, log) = observe(&mut pilot, input);
    let out = out.unwrap();
    assert_eq!(out.value, pilot.lower_text(r#"{"abc","abc"}"#).unwrap());
    assert!(out.messages.is_empty());
    // The raw pointer ran the legacy handler: attempts without admission.
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Admit { .. }))
    );
    assert_eq!(
        coverage(&log.events, Place::Extract),
        Err(Gap::Skipped),
        "direct calls are outside the companion scope"
    );
}
