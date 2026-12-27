use super::*;
use rum_host::HostFailureCode;
use rum_runtime::kernel_api::{BuiltinMessageSpec, HoldAttribute};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[path = "snapshot/system_values.rs"]
mod system_values;

fn image() -> Vec<u8> {
    let mut s = HostSession::builder()
        .with_builtin_installer(install_demo_family)
        .build();
    assert_success_text(s.eval("saved=7;later[]:=DemoRead[]"), "Null");
    s.snapshot_to_bytes().unwrap()
}

#[test]
fn restore_uses_last_reset_registrations_skipping_callbacks_and_their_guest_effects() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let config = HostConfig::default().with_builtin_installer(move |s| {
        match count.fetch_add(1, Ordering::SeqCst) {
            0 => install_order_first(s),
            1 => install_order_second(s),
            _ => panic!("unexpected installer invocation"),
        }
        let setup = s.eval_request("installerState=91").unwrap();
        assert!(setup.termination.is_none());
        s.queue_input_response("from installer");
    });
    let bytes = image();
    let mut target = HostSession::builder().with_config(config.clone()).build();
    for (expected_calls, expected) in [(1, "\"first\""), (2, "\"second\"")] {
        if expected_calls == 2 {
            target.reset();
        }
        assert_eq!(target.configuration(), config);
        assert_success_text(target.eval("installerState"), "91");
        assert_success_text(target.eval("DemoOrder[]"), expected);
        assert_eq!(
            target.restore_from_bytes(&bytes[..12]).unwrap_err().code,
            HostFailureCode::Other
        );
        assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
        assert_success_text(target.eval("installerState"), "91");
        assert_success_text(target.eval("InputString[]"), "\"from installer\"");
        for _ in 0..2 {
            target.restore_from_bytes(&bytes).unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
            assert_eq!(target.configuration(), config);
            assert_success_text(target.eval("DemoOrder[]"), expected);
            assert_success_text(
                target.eval("{installerState,saved}"),
                "List[installerState, 7]",
            );
            assert!(matches!(
                target.eval("InputString[]"),
                HostEvalOutcome::InputRequired(_)
            ));
            assert_success_text(target.resume_with_input("fresh"), "\"fresh\"");
        }
    }
}

#[test]
fn bare_target_keeps_its_registration_order_and_sandbox_checks_later_use() {
    let bytes = image();
    let config = HostConfig::default()
        .with_core_builtins(false)
        .with_builtin_installer(install_order_first)
        .with_builtin_installer(install_order_second)
        .with_builtin_installer(install_demo_family);
    let mut bare = HostSession::builder().with_config(config.clone()).build();
    bare.restore_from_bytes(&bytes).unwrap();
    assert_eq!(bare.configuration(), config);
    assert_success_text(bare.eval("1+2"), "Plus[1, 2]");
    assert_success_text(bare.eval("DemoOrder[]"), "\"second\"");
    assert_success_text(bare.eval("DemoDouble[saved]"), "14");
    assert_success_text(bare.eval("later[]"), "\"demo-read\"");

    let config = HostConfig::sandboxed().with_builtin_installer(install_demo_family);
    let mut sandbox = HostSession::builder().with_config(config.clone()).build();
    sandbox.restore_from_bytes(&bytes).unwrap();
    assert_eq!(sandbox.configuration(), config);
    assert_success_text(sandbox.eval("DemoDouble[saved]"), "14");
    assert_sandbox_denied(&mut sandbox, "later[]");
}

fn with_fallbacks(s: &mut Session) {
    s.register_builtin(
        BuiltinSpec::ordinary(
            "DemoOrder",
            "first",
            demo_order_first,
            MemoryGrowthContract::NonAmplifying,
        )
        .with_messages(&[BuiltinMessageSpec {
            tag: "issue",
            template: "from first",
        }]),
    );
    // The second handler retains the first installer's catalog template.
    install_order_second(s);
    s.register_builtin(BuiltinSpec::with_hold(
        "MetaOnly",
        "structural declaration",
        HoldAttribute::HoldAll,
        MemoryGrowthContract::NonAmplifying,
    ));
    // Inherited handlers must remain ineligible for VM dispatch. Capturing
    // and registering the merged spec alone would promote both to extensions.
    install_demo_family(s);
    for name in ["Hold", "DemoRead"] {
        s.register_builtin(BuiltinSpec::new(
            name,
            "overlay",
            MemoryGrowthContract::NonAmplifying,
        ));
    }
}

#[test]
fn restore_preserves_fallback_messages_metadata_and_refusals_on_core_and_custom_heads() {
    let mut s = HostSession::builder()
        .with_builtin_installer(with_fallbacks)
        .build();
    let expected = s.message_catalog(Some("DemoOrder::issue")).unwrap();
    assert_eq!(expected.len(), 1);
    assert!(expected[0].template.contains("from first"));
    let mut denied = Vec::new();
    for round in 0..2 {
        if round == 1 {
            s.restore_from_bytes(&image()).unwrap();
        }
        assert_eq!(
            s.message_catalog(Some("DemoOrder::issue")).as_ref(),
            Some(&expected)
        );
        assert_success_text(s.eval("DemoOrder[]"), "\"second\"");
        assert_success_text(s.eval("MetaOnly[1+1]"), "MetaOnly[Plus[1, 1]]");
        for (index, name) in ["Hold", "DemoRead"].iter().enumerate() {
            let outcome = s.eval(format!("{name}[wrote=1]"));
            let HostEvalOutcome::Failure(f) = outcome else {
                panic!("{outcome:?}")
            };
            assert_eq!(f.code, HostFailureCode::Other);
            assert!(f.message.contains(name), "{f:?}");
            if round == 0 {
                denied.push(f);
            } else {
                assert_eq!(f, denied[index]);
            }
            assert_success_text(s.eval("wrote"), "wrote");
        }
    }
}

#[test]
fn runtime_registration_changes_after_build_never_enter_the_saved_baseline() {
    let mut target = HostSession::builder()
        .with_builtin_installer(install_order_first)
        .with_builtin_installer(|s| {
            s.register_builtin(BuiltinSpec::ordinary(
                "ReplaceOrder",
                "change a registration during evaluation",
                |s, _, _| {
                    install_order_second(s);
                    Ok(Expr::small_integer(1))
                },
                MemoryGrowthContract::NonAmplifying,
            ))
        })
        .build();
    assert_success_text(target.eval("DemoOrder[]"), "\"first\"");
    assert_success_text(target.eval("ReplaceOrder[]"), "1");
    assert_success_text(target.eval("DemoOrder[]"), "\"second\"");
    let bytes = target.snapshot_to_bytes().unwrap();
    target.restore_from_bytes(&bytes).unwrap();
    assert_success_text(target.eval("DemoOrder[]"), "\"first\"");
}

#[test]
fn a_later_empty_attribute_registration_keeps_the_previous_hold() {
    let mut s = HostSession::builder()
        .with_builtin_installer(|s| {
            s.register_builtin(BuiltinSpec::with_hold(
                "DemoOrder",
                "hold",
                HoldAttribute::HoldAll,
                MemoryGrowthContract::NonAmplifying,
            ));
            install_order_second(s);
        })
        .build();
    assert_success_text(s.eval("DemoOrder[wrote=1]"), "\"second\"");
    assert_success_text(s.eval("wrote"), "wrote");
    s.restore_from_bytes(&image()).unwrap();
    assert_success_text(s.eval("DemoOrder[wrote=1]"), "\"second\"");
    assert_success_text(s.eval("wrote"), "wrote");
}

#[test]
fn a_catalog_registered_by_the_target_installer_remains_available_without_automatic_core() {
    let mut target = HostSession::builder()
        .with_core_builtins(false)
        .with_builtin_installer(rum_stdlib::install_core)
        .build();
    let own = target.snapshot_to_bytes().unwrap();
    for round in 0..4 {
        match round {
            1 => target.restore_from_bytes(&own).unwrap(),
            2 => target.restore_from_bytes(&image()).unwrap(),
            3 => target.reset(),
            _ => {}
        }
        assert!(!target.configuration().install_core_builtins);
        assert_success_text(target.eval("6*7"), "42");
        assert_success_text(target.eval("Table[i+1,{i,2}]"), "List[2, 3]");
        system_values::assert_core_values(&mut target);
    }
}

#[test]
fn restore_keeps_accounting_companions_and_forgets_a_replaced_companion() {
    let config = HostConfig::default()
        .with_resource_limits(rum_host::HostResourceLimits {
            eval_memory_limit: Some(64 * 1024 * 1024),
            ..Default::default()
        })
        .with_builtin_installer(|s| {
            for name in ["DemoOrder", "DemoArmed"] {
                s.register_accounting_builtin(
                    BuiltinSpec::ordinary(
                        name,
                        "legacy",
                        demo_order_first,
                        MemoryGrowthContract::NonAmplifying,
                    ),
                    |_, _, _| Ok(Expr::string("armed")),
                );
            }
            install_order_second(s);
        });
    let mut target = HostSession::builder().with_config(config.clone()).build();
    for round in 0..2 {
        if round == 1 {
            target.restore_from_bytes(&image()).unwrap();
        }
        assert_eq!(target.configuration(), config);
        assert_success_text(target.eval("DemoOrder[]"), "\"second\"");
        assert_success_text(target.eval("DemoArmed[]"), "\"armed\"");
    }
}
