//! Host construction starts from with_config, including reset and binary stages.
use super::super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn check(s: &mut HostSession, stock: bool) {
    let text = "x".repeat(65536);
    let body = format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}]"#);
    for limit in [Some(850000), Some(8388608), None] {
        let input = match limit {
            Some(n) => format!("MemoryConstrained[{body},{n},blocked]"),
            None => body.clone(),
        };
        let HostEvalOutcome::Success(out) = s.eval(input) else {
            panic!("expected Extract result")
        };
        assert!(out.messages.is_empty() && out.termination.is_none() && out.prints.is_empty());
        assert!(s.runtime_for_test().active_memory_limit().is_none());
        if stock && limit == Some(850000) {
            assert_eq!(out.value.text, "blocked");
            assert_eq!(out.value.typed, HostTyped::Symbol("blocked".into()));
        } else {
            let HostTyped::List(items) = out.value.typed else {
                panic!("unexpected host Extract fallback")
            };
            assert_eq!(items.len(), 3);
            assert!(
                items
                    .iter()
                    .all(|item| matches!(item, HostTyped::Str(value) if *value == text))
            );
        }
    }
    assert!(matches!(
        s.eval("6*7"),
        HostEvalOutcome::Success(out) if out.value.typed == HostTyped::Integer(42)
            && out.messages.is_empty() && out.termination.is_none() && out.prints.is_empty()
    ));
}

#[test]
fn host_profiles_reset_to_fresh_stock_even_after_a_successful_restore() {
    for config in [
        HostConfig::default(),
        HostConfig::scripting(),
        HostConfig::sandboxed(),
        HostConfig::hermetic(),
    ] {
        let mut s = HostSession::builder().with_config(config).build();
        let image = s.snapshot_to_bytes().unwrap();
        check(&mut s, true);
        s.restore_from_bytes(&image).unwrap();
        check(&mut s, false);
        s.reset();
        check(&mut s, true);
    }
}

fn unrelated(s: &mut rum_runtime::Session) {
    let spec = rum_runtime::core_builtin_specs()
        .iter()
        .find(|spec| spec.name == "Extract")
        .unwrap();
    s.register_builtin(rum_runtime::BuiltinSpec {
        name: "OtherHead",
        ..*spec
    });
}

#[test]
fn ordered_installers_distinguish_a_dirty_start_from_an_unrelated_tail() {
    let unrelated: fn(&mut rum_runtime::Session) = unrelated;
    // Keep the same image across targets. Repeated installation appends
    // duplicate default markers, which the binary exporter cannot encode.
    let bytes = HostSession::new().snapshot_to_bytes().unwrap();
    for (automatic, first, second, stock) in [
        (true, unrelated, unrelated, true),
        (false, rum_stdlib::install_core, unrelated, true),
        (false, unrelated, rum_stdlib::install_core, false),
        (true, rum_stdlib::install_core, unrelated, false),
    ] {
        let mut s = HostSession::builder()
            .with_core_builtins(automatic)
            .with_builtin_installer(first)
            .with_builtin_installer(second)
            .build();
        check(&mut s, stock);
        s.reset();
        check(&mut s, stock);
        s.restore_from_bytes(&bytes).unwrap();
        check(&mut s, false);
    }
}

#[test]
fn manual_install_uses_only_the_current_sessions_admission_history() {
    for before in [false, true] {
        let mut host = HostSession::builder()
            .with_core_builtins(false)
            .with_builtin_installer(move |s| {
                if before {
                    s.eval_request("17").unwrap();
                } else {
                    s.eval_text("17").unwrap();
                }
                rum_stdlib::install_core(s);
            })
            .build();
        check(&mut host, !before);
        assert!(host.restore_from_bytes(b"broken").is_err());
        check(&mut host, !before);
        host.reset();
        check(&mut host, !before);
    }
}

#[test]
fn failed_restore_does_not_reset_or_invent_an_admission_on_a_bare_host() {
    for used in [false, true] {
        let mut host = HostSession::builder().with_core_builtins(false).build();
        if used {
            assert!(matches!(host.eval("17"), HostEvalOutcome::Success(out)
                if out.value.typed == HostTyped::Integer(17)));
        }
        assert!(host.restore_from_bytes(b"broken").is_err());
        rum_stdlib::install_core(host.runtime_for_test());
        check(&mut host, !used);
        host.reset();
        rum_stdlib::install_core(host.runtime_for_test());
        check(&mut host, true);
    }
}

#[test]
fn a_late_stage_failure_preserves_both_live_origins() {
    let mut source = HostSession::new();
    assert!(matches!(
        source.eval("sentinel=99;z=18446744073709551616"),
        HostEvalOutcome::Success(_)
    ));
    let bytes = source.snapshot_to_bytes().unwrap();
    for stock in [true, false] {
        let config = HostConfig::default().with_resource_limits(HostResourceLimits {
            integer_work_limit: 1,
            ..Default::default()
        });
        let mut builder = HostSession::builder().with_config(config);
        if !stock {
            builder = builder.with_builtin_installer(rum_stdlib::install_core);
        }
        let mut s = builder.build();
        assert!(matches!(s.eval("sentinel=17"), HostEvalOutcome::Success(_)));
        let err = s.restore_from_bytes(&bytes).unwrap_err();
        assert_eq!(
            err.message,
            "snapshot restore failed: snapshot integer work limit"
        );
        assert!(matches!(
            s.eval("sentinel"),
            HostEvalOutcome::Success(out) if out.value.typed == HostTyped::Integer(17)
        ));
        check(&mut s, stock);
    }
}

#[test]
fn fresh_host_and_reset_keep_stock_extract_until_rewritten_or_restored() {
    let image = HostSession::new().snapshot_to_bytes().unwrap();
    for (automatic, extra) in [(true, false), (true, true), (false, true)] {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut builder = HostSession::builder().with_core_builtins(automatic);
        if extra {
            let counter = calls.clone();
            builder = builder.with_builtin_installer(move |s| {
                counter.fetch_add(1, Ordering::Relaxed);
                if automatic {
                    s.bind_core_vm_builtins(|s| {
                        let spec = *s
                            .registered_builtin_specs()
                            .find(|spec| spec.name == "Extract")
                            .unwrap();
                        s.register_builtin(spec);
                    });
                } else {
                    rum_stdlib::install_core(s);
                }
            });
        }
        let mut host = builder.build();
        let stock = !automatic || !extra;
        check(&mut host, stock);
        host.reset();
        check(&mut host, stock);
        host.restore_from_bytes(&image).unwrap();
        check(&mut host, false);
        assert_eq!(calls.load(Ordering::Relaxed), usize::from(extra) * 2);
    }
}

#[test]
fn failed_import_keeps_the_live_host_and_bare_sessions_stay_empty() {
    let mut host = HostSession::new();
    assert!(matches!(
        host.eval("sentinel=17"),
        HostEvalOutcome::Success(_)
    ));
    assert!(host.restore_from_bytes(b"broken").is_err());
    assert!(matches!(
        host.eval("sentinel"),
        HostEvalOutcome::Success(out) if out.value.typed == HostTyped::Integer(17)
    ));
    check(&mut host, true);
    let mut bare = HostSession::builder().with_core_builtins(false).build();
    let image = bare.snapshot_to_bytes().unwrap();
    for stage in 0..3 {
        match stage {
            0 => (),
            1 => bare.reset(),
            _ => bare.restore_from_bytes(&image).unwrap(),
        }
        assert!(
            !bare
                .runtime_for_test()
                .registered_builtin_specs()
                .any(|spec| spec.name == "Extract")
        );
    }
}
