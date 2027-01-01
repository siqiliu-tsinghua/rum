//! Host construction starts from with_config, including reset and binary stages.
use super::super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn check(s: &mut HostSession) {
    // Bracketed in the stdlib test by a stock refusal and an installed
    // success for this identical request.
    let text = "x".repeat(65536);
    let input =
        format!(r#"MemoryConstrained[Extract[{{"{text}"}},{{{{1}},{{1}},{{1}}}}],850000,blocked]"#);
    let HostEvalOutcome::Success(out) = s.eval(input) else {
        panic!("expected Extract result")
    };
    assert!(out.messages.is_empty() && out.termination.is_none());
    let HostTyped::List(items) = out.value.typed else {
        panic!("unexpected host Extract fallback")
    };
    assert_eq!(items.len(), 3);
    assert!(
        items
            .iter()
            .all(|item| matches!(item, HostTyped::Str(value) if *value == text))
    );
    assert!(s.runtime_for_test().active_memory_limit().is_none());
}

#[test]
fn configured_host_reset_and_binary_restore_preserve_legacy_extract() {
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
        check(&mut host);
        host.reset();
        check(&mut host);
        host.restore_from_bytes(&image).unwrap();
        check(&mut host);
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
    check(&mut host);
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
