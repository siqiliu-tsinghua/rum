//! Only a fresh Build after the policy checks can reach the selected path.
use super::{super::calibration::fixture, *};
use crate::runtime::{Capability, CapabilityPolicy, profiling, system_expr};

#[test]
fn native_reentry_resolves_anew_but_generic_and_raw_entries_do_not() {
    check_entries();
}

fn check_entries() {
    let mut s = fixture(|s, _, args| {
        assert_eq!(s.active_memory_limit(), Some(HIGH));
        let call = s.lower_text("Extract[{42},{{1},{1}}]")?;
        if args[0] == Expr::small_integer(0) {
            return s.evaluate(call);
        }
        let Expr::Call {
            head,
            args: positions,
        } = call
        else {
            panic!("invalid fixture")
        };
        let name = Symbol::system("Extract");
        let handler = s
            .builtin_dispatch_spec_for_symbol(&name)
            .unwrap()
            .handler
            .unwrap();
        match &args[0] {
            i if *i == Expr::small_integer(1) => s.invoke_vm_handler(handler, name, &positions),
            i if *i == Expr::small_integer(2) => s.run_builtin_handler(handler, &head, &positions),
            _ => handler(s, &head, &positions),
        }
    });
    for path in 0..4 {
        let input = format!("MemoryConstrained[GrowthFixture[{path}],{HIGH},blocked]");
        let (out, log) = observe(&mut s, &input);
        let out = out.unwrap();
        assert_eq!(out.value, s.lower_text("{42,42}").unwrap());
        assert!(out.messages.is_empty());
        let open = log
            .events
            .iter()
            .find(|e| e.action == Action::Open)
            .unwrap();
        let fixture = Symbol::system("GrowthFixture");
        if path == 3 {
            assert_eq!(open.key.name, fixture);
        } else {
            assert_eq!(open.key.name, Symbol::system("Extract"));
            assert_eq!(log.events[open.key.parent.unwrap()].key.name, fixture);
        }
        if path == 0 {
            assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
            assert!(
                log.events
                    .iter()
                    .any(|e| e.action == Action::Plan(Step::Start(2)))
            );
        } else {
            assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
            assert!(!log.events.iter().any(|e| matches!(
                e.action,
                Action::Project { .. } | Action::Plan(Step::Start(_))
            )));
        }
    }
}

#[test]
fn profiling_keeps_both_fresh_and_generic_entries() {
    let _lease = profiling::logical::test_support::enabled();
    assert!(profiling::lexical_profile_enabled());
    check_entries();
    let (out, log) = observe(&mut Session::new(), REQUEST);
    assert!(out.unwrap().messages.is_empty());
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
}

#[test]
fn stock_pure_allowed_and_unarmed_calls_do_not_install_a_route() {
    let mut s = Session::new();
    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
    let (out, log) = observe(&mut s, "Extract[{42},{{1},{1},{1}}]");
    assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
    assert!(s.accounting_route.is_none());
    let (armed, log) = observe(&mut s, REQUEST);
    assert_eq!(armed.unwrap(), out.unwrap());
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
}

fn denied(cap: Capability, paired: bool) -> Session {
    let mut s = Session::new();
    let mut spec = s
        .builtin_dispatch_spec_for_symbol(&Symbol::system("Extract"))
        .unwrap()
        .with_capability(cap);
    spec.handler = Some(|_, _, _| panic!("denied handler ran"));
    if paired {
        let since = s.engine.generation();
        s.register_accounting_builtin(spec, |_, _, _| panic!("denied companion ran"));
        s.bind_vm_catalog(since);
    } else {
        s.register_vm_fixture(spec);
    }
    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
    s
}

#[test]
fn sandbox_and_valueq_refuse_before_handler_or_companion() {
    for cap in [
        Capability::FileRead,
        Capability::FileWrite,
        Capability::Process,
    ] {
        let trial = cap != Capability::FileRead;
        let input = if trial {
            "MemoryConstrained[ValueQ[Extract[{42},{{1}}]],8388608,blocked]"
        } else {
            REQUEST
        };
        let expected = denied(cap, false).eval_request(input).unwrap();
        if trial {
            assert_eq!(expected.value, system_expr("False"));
            assert!(expected.messages.is_empty());
        } else {
            assert_eq!(expected.value, system_expr("$Failed"));
            assert_eq!(expected.messages.len(), 1);
            let m = &expected.messages[0];
            assert_eq!(
                (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
                (
                    "General",
                    "sandbox",
                    "Extract is not permitted in this sandbox."
                )
            );
        }
        for paired in [true, false] {
            let mut s = denied(cap, paired);
            let (out, log) = observe(&mut s, input);
            assert_eq!(out.unwrap(), expected);
            assert!(!s.value_q_effect_suppression_active);
            assert!(
                !log.events
                    .iter()
                    .any(|e| e.key.name == Symbol::system("Extract")
                        || matches!(e.action, Action::Plan(_)))
            );
            assert!(
                s.accounting_shadow()
                    .is_none_or(|s| s.snapshot().callbacks == 0)
            );
        }
    }
}

#[test]
fn alias_and_copied_handler_never_grant_origin() {
    for name in ["SavedExtract", "LeafCount"] {
        let mut s = Session::new();
        let mut spec = s
            .builtin_dispatch_spec_for_symbol(&Symbol::system("Extract"))
            .unwrap();
        spec.name = name;
        if name == "LeafCount" {
            // A native Build path with the same handler but a different System name.
            s.register_vm_fixture(spec);
        } else {
            s.register_builtin(spec);
        }
        for (called, selected) in [(name, false), ("Extract", true)] {
            let (out, log) = observe(&mut s, &REQUEST.replace("Extract", called));
            let out = out.unwrap();
            assert_eq!(out.value, s.lower_text("{42,42,42}").unwrap());
            assert!(out.messages.is_empty());
            assert!(s.has_stock_extract());
            assert_eq!(
                coverage(&log.events, Place::Extract),
                if selected { Ok(()) } else { Err(Gap::Skipped) }
            );
            assert_eq!(
                log.events
                    .iter()
                    .filter(|e| matches!(e.action, Action::Plan(Step::Start(_))))
                    .count(),
                usize::from(selected)
            );
        }
    }
}
