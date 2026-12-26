use super::*;
use crate::runtime::session::binary_snapshot::budget::TIMEOUT;
use crate::runtime::{MIN_SUPPORTED_NATIVE_STACK_BYTES, scoping::identity::FreshClass};

#[test]
fn wrappers_do_not_dispatch_preparation_guards_initializers_or_providers() {
    use super::super::hostile::{EFFECTS, instrumented};
    let mut control = instrumented();
    eval(
        &mut control,
        r#"DefinePackage["Pkg`", Public[{exposed}], hidden = SnapshotProbe[]]"#,
    );
    assert_eq!(EFFECTS.replace(0), 1);
    assert_eq!(encode(&control), Err("dynamic package initializer"));
    let mut f = Frame::with(call(8, &[]));
    f.names.push(system("SnapshotProbe"));
    assert_eq!(
        import(&f.bytes(), instrumented()).err(),
        Some("dynamic package initializer")
    );
    f.names[7] = system("SetDelayed");
    f.units[0] = record(call(
        4,
        &[
            string("Pkg`"),
            public(),
            call(7, &[call(1, &[call(8, &[])]), zero()]),
        ],
    ));
    assert_eq!(
        import(&f.bytes(), instrumented()).err(),
        Some("dynamic package lhs")
    );
    assert_eq!(EFFECTS.get(), 0);

    let mut s = instrumented();
    eval(
        &mut s,
        r#"DefinePackage["Inert`", Public[{probe, run}],
        delayed := SnapshotProbe[];
        h[x_] := Print[SnapshotProbe[], Get["probe.rum"], InputString["probe"]] /; SnapshotProbe[];
        run[] := h[1]; probe[] := delayed]"#,
    );
    let bytes = encode(&s).unwrap();
    let mut restored = import(&bytes, instrumented()).unwrap();
    assert_eq!(encode(&restored).unwrap(), bytes);
    assert!(restored.pending_input_request().is_none());
    assert!(restored.messages.is_empty());
    assert!(restored.take_prints().is_empty());
    assert_eq!(EFFECTS.get(), 0);
    assert_eq!(
        eval(&mut restored, "Inert`probe[]"),
        Expr::small_integer(42)
    );
    assert_eq!(EFFECTS.replace(0), 1);
}

#[test]
fn bad_wrappers_and_early_expiry_consume_no_process_text_or_ids() {
    const FLAG: &str = "RUM_TEST_V1_UNIT_PRECHECK";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::units::staging::bad_wrappers_and_early_expiry_consume_no_process_text_or_ids",
            FLAG,
            "1",
        );
        return;
    }
    let mut overflow = Session::new();
    overflow.next_source_unit_epoch = u64::MAX;
    let before = named("beforePrivatePrecheck").interned_id();
    let serial = FreshClass::Sealed.last_serial();
    let mut f = Frame::with(zero());
    let valid = f.bytes();
    assert_eq!(
        import(&valid, overflow).err(),
        Some("sealed unit epoch exhausted")
    );
    for (phase, visits) in [
        (Phase::Units, 2),
        (Phase::Wrapper, 15),
        (Phase::Relink, 10),
        (Phase::UnitInstall, 0),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        assert_eq!(
            import_until(&valid, Session::new(), clock).err(),
            Some(TIMEOUT),
            "{phase:?}"
        );
    }
    let assignment = call(7, &[symbol(1), zero()]);
    let ctx = string("Pkg`");
    for (wrapper, error) in [
        (
            call(4, &[string("Wrong`"), public(), assignment.clone()]),
            "invalid package wrapper",
        ),
        (
            call(4, &[ctx.clone(), public(), public(), assignment.clone()]),
            "duplicate tier declaration",
        ),
        (
            call(
                4,
                &[
                    ctx.clone(),
                    public(),
                    assignment.clone(),
                    assignment.clone(),
                ],
            ),
            "ambiguous package assignment",
        ),
        (
            call(
                4,
                &[ctx.clone(), public(), assignment.clone(), call(0, &[])],
            ),
            "unsupported package form",
        ),
        (
            call(
                4,
                &[ctx.clone(), public(), call(7, &[symbol(1), symbol(0)])],
            ),
            "dynamic package initializer",
        ),
        (
            call(
                4,
                &[ctx.clone(), public(), call(7, &[symbol(1), call(0, &[])])],
            ),
            "dynamic package initializer",
        ),
        (
            call(
                4,
                &[
                    ctx.clone(),
                    call(6, &[call(5, &[symbol(1)])]),
                    call(7, &[symbol(0), zero()]),
                ],
            ),
            "inconsistent tier declaration",
        ),
    ] {
        f.units[0] = record(wrapper);
        reject(&f.bytes(), error);
    }
    let mut f = Frame::with(zero());
    f.names[7] = system("SetDelayed");
    f.units[0] = record(call(
        4,
        &[
            ctx.clone(),
            public(),
            call(7, &[call(1, &[call(0, &[])]), zero()]),
        ],
    ));
    reject(&f.bytes(), "dynamic package lhs");
    f.units[0] = record(call(
        4,
        &[
            ctx,
            public(),
            call(7, &[call(1, &[]), zero()]),
            call(7, &[call(1, &[]), symbol(0)]),
        ],
    ));
    reject(&f.bytes(), "duplicate rule identity");
    assert_eq!(FreshClass::Sealed.last_serial(), serial);
    assert_eq!(named("afterPrivatePrecheck").interned_id(), before + 1);
}

#[test]
fn a_deep_wrapper_unwinds_iteratively_before_and_after_install() {
    std::thread::Builder::new()
        .stack_size(MIN_SUPPORTED_NATIVE_STACK_BYTES)
        .spawn(|| {
            let bytes = limits::deep(125);
            for (phase, visits) in [
                (Phase::Materialize, 330),
                (Phase::UnitInstall, 4),
                (Phase::DefinitionInstall, 0),
                (Phase::Finish, 0),
            ] {
                teardown::RELEASED.set(0);
                let deadline = Deadline::expire_after(phase, visits);
                assert_eq!(
                    import_until(&bytes, Session::new(), deadline).err(),
                    Some(TIMEOUT),
                    "{phase:?}"
                );
                assert!(teardown::RELEASED.get() > 16, "{phase:?}");
            }
            roundtrip(&bytes);

            // Distinct deep trees coexist here. Both the held wrapper and
            // the derived private rule live through matcher construction.
            let mut f = Frame::with(zero());
            f.names[7] = system("SetDelayed");
            let nested = [[link(4, 1), symbol(5)].concat().repeat(124), zero()].concat();
            f.units[0] = record(call(
                4,
                &[
                    string("Pkg`"),
                    public(),
                    call(7, &[call(1, &[nested]), zero()]),
                ],
            ));
            let bytes = f.bytes();
            for (phase, visits) in [(Phase::Matcher, 120), (Phase::Finish, 0)] {
                teardown::RELEASED.set(0);
                teardown::RETIRED.set(0);
                let clock = Deadline::expire_after(phase, visits);
                assert_eq!(
                    import_until(&bytes, Session::new(), clock).err(),
                    Some(TIMEOUT),
                    "{phase:?}"
                );
                assert!(teardown::RELEASED.get() > 128, "{phase:?}");
                assert!(teardown::RETIRED.get() > 16, "{phase:?}");
            }
            roundtrip(&bytes);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn interrupted_unit_validation_or_rebuild_never_replaces_the_caller() {
    let mut source = crate::runtime::test_builtins::session_with_test_control_builtins();
    for ctx in ["One`", "Two`"] {
        eval(
            &mut source,
            &format!(
                r#"DefinePackage["{ctx}", Public[{{f}}], SetAttributes[t, Protected]; p[x_] := t[x]; f[x_] := p[x]]"#
            ),
        );
    }
    let bytes = encode(&source).unwrap();
    let mut caller = Session::new();
    eval(&mut caller, "untouched = 11");
    let prior = encode(&caller).unwrap();
    for (phase, visits) in [
        (Phase::Units, 5),
        (Phase::Value, 18),
        (Phase::Wrapper, 51),
        (Phase::Relink, 30),
        (Phase::UnitInstall, 2),
        (Phase::UnitInstall, 9),
        (Phase::DefinitionInstall, 3),
        (Phase::Matcher, 3),
        (Phase::Finish, 1),
    ] {
        let deadline = Deadline::expire_after(phase, visits);
        let mut status = Ok(());
        match import_until(&bytes, Session::new(), deadline) {
            Ok(s) => caller = s,
            Err(e) => status = Err(e),
        }
        assert_eq!(status, Err(TIMEOUT), "{phase:?} {visits}");
        assert_eq!(encode(&caller).unwrap(), prior);
    }
    let mut disabled = Session::new();
    disabled.set_recursion_limit(0);
    assert_eq!(encode(&import(&bytes, disabled).unwrap()).unwrap(), bytes);
}
