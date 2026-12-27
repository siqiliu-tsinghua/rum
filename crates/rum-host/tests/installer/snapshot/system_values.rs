use super::*;
use rum_runtime::kernel_api::TrustedSystemDownValueLhs;

pub(super) fn assert_core_values(target: &mut HostSession) {
    assert_success_text(target.eval("{Default[Plus],Default[Times]}"), "List[0, 1]");
    assert_success_text(
        target.eval("UppercaseLetters"),
        r#""ABCDEFGHIJKLMNOPQRSTUVWXYZ""#,
    );
    assert_success_text(
        target.eval(
            "{StringLength[LowercaseLetters],StringLength[DigitCharacters],\
             StringLength[PunctuationCharacters],StringLength[Alphanumeric],\
             StringLength[WhitespaceCharacters]}",
        ),
        "List[26, 10, 32, 62, 4]",
    );
}

#[test]
fn system_own_values_from_the_target_stay_outside_the_image() {
    let mut source = HostSession::builder()
        .with_core_builtins(false)
        .with_builtin_installer(|s| s.install_system_own_value("Constant", Expr::small_integer(17)))
        .build();
    assert_success_text(source.eval("System`Constant"), "17");
    let bytes = source.snapshot_to_bytes().unwrap();
    let mut bare = HostSession::builder().with_core_builtins(false).build();
    assert_eq!(bytes, bare.snapshot_to_bytes().unwrap());
    bare.restore_from_bytes(&bytes).unwrap();
    assert_success_text(bare.eval("System`Constant"), "Constant");

    let mut target = HostSession::builder()
        .with_core_builtins(false)
        .with_builtin_installer(|s| s.install_system_own_value("Constant", Expr::small_integer(42)))
        .build();
    assert_success_text(target.eval("System`Constant"), "42");
    for _ in 0..2 {
        target.restore_from_bytes(&bytes).unwrap();
        assert_success_text(target.eval("System`Constant"), "42");
        assert_eq!(target.snapshot_to_bytes().unwrap(), bytes);
    }
}

#[test]
fn trusted_defaults_replay_without_a_catalog_and_do_not_cross_the_wire() {
    let mut source = HostSession::builder()
        .with_core_builtins(false)
        .with_builtin_installer(|s| {
            s.install_system_down_value(
                TrustedSystemDownValueLhs::default_for_plus(),
                Expr::small_integer(17),
            );
        })
        .build();
    let query = "System`Default[System`Plus]";
    assert_success_text(source.eval(query), "17");
    let bytes = source.snapshot_to_bytes().unwrap();
    let mut bare = HostSession::builder().with_core_builtins(false).build();
    assert_eq!(bytes, bare.snapshot_to_bytes().unwrap());
    bare.restore_from_bytes(&bytes).unwrap();
    assert_success_text(bare.eval(query), "Default[Plus]");
    let mut core = HostSession::new();
    core.restore_from_bytes(&bytes).unwrap();
    assert_success_text(core.eval("{Default[Plus],Default[Times]}"), "List[0, 1]");

    let mut target = HostSession::builder()
        .with_core_builtins(false)
        .with_builtin_installer(|s| {
            s.install_system_down_value(
                TrustedSystemDownValueLhs::default_for_plus(),
                Expr::small_integer(42),
            );
        })
        .build();
    assert_success_text(target.eval(query), "42");
    for _ in 0..2 {
        target.restore_from_bytes(&bytes).unwrap();
        assert_success_text(target.eval(query), "42");
        assert_eq!(target.snapshot_to_bytes().unwrap(), bytes);
    }
}

#[test]
fn target_overrides_precede_imported_user_defaults_and_reset_recaptures_them() {
    let mut source = HostSession::new();
    assert_success_text(source.eval("Default[f]=8;f[x_.]:=x+1"), "Null");
    let bytes = source.snapshot_to_bytes().unwrap();

    for automatic in [false, true] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut target = HostSession::builder()
            .with_core_builtins(automatic)
            .with_builtin_installer(move |s| {
                if !automatic {
                    rum_stdlib::install_core(s);
                }
                s.install_system_own_value("UppercaseLetters", Expr::string("first"));
                s.install_system_down_value(
                    TrustedSystemDownValueLhs::default_for_plus(),
                    Expr::small_integer(61),
                );
            })
            .with_builtin_installer(move |s| {
                let n = 31 + count.fetch_add(1, Ordering::SeqCst) as i64;
                s.install_system_down_value(
                    TrustedSystemDownValueLhs::default_for_times(),
                    Expr::small_integer(23),
                );
                s.install_system_down_value(
                    TrustedSystemDownValueLhs::default_for_plus(),
                    Expr::small_integer(n),
                );
                s.install_system_own_value("UppercaseLetters", Expr::small_integer(n));
                // Evaluated installer effects, including a user suffix on the
                // same owner, must not turn into registrations.
                let setup = s.eval_request("Default[discard]=55;guest=91").unwrap();
                assert!(setup.termination.is_none());
            })
            .build();

        for (expected_calls, n) in [(1, 31), (2, 32)] {
            if expected_calls == 2 {
                target.reset();
            }
            let query = "{UppercaseLetters,Default[Plus],Default[Times],Default[discard],guest}";
            let built = format!("List[{n}, {n}, 23, 55, 91]");
            assert_success_text(target.eval(query), &built);
            let failure = target.restore_from_bytes(&bytes[..12]).unwrap_err();
            assert_eq!(failure.code, HostFailureCode::Other);
            assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
            assert_success_text(target.eval(query), &built);
            for _ in 0..2 {
                target.restore_from_bytes(&bytes).unwrap();
                assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
                assert_eq!(target.snapshot_to_bytes().unwrap(), bytes);
                assert_success_text(
                    target.eval(query),
                    &format!("List[{n}, {n}, 23, Default[discard], guest]"),
                );
                assert_success_text(target.eval("{Default[f],f[]}"), "List[8, 9]");
            }
        }
    }
}

#[test]
fn replay_never_evaluates_installed_values() {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let mut target = HostSession::builder()
        .with_builtin_installer(|s| {
            s.register_builtin(BuiltinSpec::ordinary(
                "CountRuns",
                "observe evaluation of a stored rhs",
                |_, _, _| {
                    RUNS.fetch_add(1, Ordering::SeqCst);
                    Ok(Expr::small_integer(7))
                },
                MemoryGrowthContract::NonAmplifying,
            ));
            let rhs = Expr::call(Expr::system_symbol("CountRuns"), vec![]);
            s.install_system_own_value("UppercaseLetters", rhs.clone());
            s.install_system_down_value(TrustedSystemDownValueLhs::default_for_times(), rhs);
        })
        .build();
    target.restore_from_bytes(&image()).unwrap();
    assert_eq!(RUNS.load(Ordering::SeqCst), 0);
    assert_success_text(
        target.eval("{UppercaseLetters,Default[Times]}"),
        "List[7, 7]",
    );
    assert_eq!(RUNS.load(Ordering::SeqCst), 2);
}

#[test]
fn a_guarded_installer_default_rejects_before_swap_and_leaves_a_wait_resumable() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let mut target = HostSession::builder()
        .with_builtin_installer(move |s| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                // The trusted store splits Condition into a guard. Such a
                // row cannot match the promised immediate, unguarded prefix.
                s.install_system_down_value(
                    TrustedSystemDownValueLhs::default_for_times(),
                    Expr::call(
                        Expr::system_symbol("Condition"),
                        vec![Expr::small_integer(3), Expr::system_symbol("True")],
                    ),
                );
            }
        })
        .build();
    assert!(matches!(
        target.eval("live=81;InputString[]"),
        HostEvalOutcome::InputRequired(_)
    ));
    let bytes = image();
    let failure = target.restore_from_bytes(&bytes).unwrap_err();
    assert_eq!(failure.code, HostFailureCode::Other);
    assert!(failure.messages.is_empty() && failure.prints.is_empty());
    assert!(failure.trace.is_empty() && failure.outputs.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_success_text(target.resume_with_input("alive"), r#""alive""#);
    assert_success_text(target.eval("{live,saved}"), "List[81, saved]");
    target.reset();
    target.restore_from_bytes(&bytes).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_success_text(
        target.eval("{live,saved,Default[Times]}"),
        "List[live, 7, 1]",
    );
}

#[test]
fn replayed_baseline_counts_toward_the_target_memory_limit() {
    let config = HostConfig::default()
        .with_core_builtins(false)
        .with_resource_limits(rum_host::HostResourceLimits {
            eval_memory_limit: Some(1024 * 1024),
            ..Default::default()
        });
    let mut bare = HostSession::builder().with_config(config.clone()).build();
    let bytes = bare.snapshot_to_bytes().unwrap();
    bare.restore_from_bytes(&bytes).unwrap();
    let mut target = HostSession::builder()
        .with_config(config)
        .with_builtin_installer(|s| {
            s.install_system_own_value("Heavy", Expr::string("x".repeat(2 * 1024 * 1024)));
        })
        .build();
    let failure = target.restore_from_bytes(&bytes).unwrap_err();
    assert_eq!(failure.code, HostFailureCode::Other);
    assert_eq!(
        failure.message,
        "snapshot restore failed: restored definitions exceed memory limit"
    );
}
