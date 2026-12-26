use super::super::hostile::{EFFECTS, instrumented};
use super::*;
use crate::runtime::MIN_SUPPORTED_NATIVE_STACK_BYTES;
use std::path::Path;

fn hostile() -> Bytes {
    let system = |name: &[u8]| [text(b"System`"), text(name), vec![0; 9]].concat();
    let call = |i| [link(4, 0), link(0, i)].concat();
    let payload = [
        link(4, 4),
        link(0, 3),
        call(4),
        call(2),
        link(4, 1),
        link(0, 1),
        vec![1],
        text(b"probe.rum"),
        call(4),
    ]
    .concat();
    let base = pack(
        &[
            named_key("holder", 0),
            system(b"Get"),
            system(b"InputString"),
            system(b"Print"),
            system(b"SnapshotProbe"),
        ],
        &[high(0)],
        &[own_row(0, zero())],
    );
    attach(
        base,
        &[entry(
            0,
            1,
            &[option(1, 0, payload.clone()), option(4, 1, payload.clone())],
            Some(payload.clone()),
            &[message(b"probe", [1, 1], &[payload.clone(), payload])],
        )],
    )
}

#[test]
fn neither_success_nor_failure_dispatches_any_metadata_field_or_provider() {
    let mut control = instrumented();
    eval(&mut control, "Print[SnapshotProbe[]]");
    control.entropy_source().unwrap().fill(&mut [0; 8]).unwrap();
    control.file_io().unwrap().probe(Path::new("probe.rum"));
    assert_eq!(EFFECTS.replace(0), 15);
    let bytes = hostile();
    let mut stage = instrumented();
    stage.tracing_enabled = true;
    stage.resource_limits.recursion_limit = 0;
    let mut s = import(&bytes, stage).unwrap();
    assert!(s.trace_events.is_empty());
    assert!(s.pending_input_request().is_none());
    assert!(s.take_prints().is_empty());
    assert!(s.messages.is_empty());
    assert_eq!(encode(&s).unwrap(), bytes);
    assert_eq!(EFFECTS.get(), 0);
    for (phase, visits) in [
        (Phase::Attached, 3),
        (Phase::AttachedInstall, 5),
        (Phase::Materialize, 24),
        (Phase::Finish, 1),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        assert_eq!(
            import_until(&bytes, instrumented(), clock).err(),
            Some(TIMEOUT)
        );
        assert_eq!(EFFECTS.get(), 0);
    }
    let mut truncated = bytes;
    truncated.pop();
    assert!(import(&truncated, instrumented()).is_err());
    assert_eq!(EFFECTS.get(), 0);
}

#[test]
fn one_deadline_covers_capture_write_borrowed_checks_and_both_rebuilds() {
    let messages = (0..1024)
        .map(|i| message(format!("m{i:04}").as_bytes(), [1, 1], &[zero(), zero()]))
        .collect::<Vec<_>>();
    let bytes = single(entry(
        0,
        0x8000,
        &[option(0, 0, zero())],
        Some(zero()),
        &messages,
    ));
    let s = roundtrip(&bytes);
    assert_eq!(s.message_symbol_counts[&named("x")], 1024);
    assert!(s.message_symbol_counts.capacity() < 1024);
    for (phase, visits) in [
        (Phase::Capture, 1500),
        (Phase::Write, 1500),
        (Phase::Attached, 500),
        (Phase::Value, 1700),
        (Phase::Finish, 0),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        assert_eq!(encode_until(&s, clock), Err(TIMEOUT), "{phase:?}");
        assert_eq!(encode(&s).unwrap(), bytes);
    }
    let mut target = Session::new();
    eval(&mut target, "keep = 11");
    let original = encode(&target).unwrap();
    for (phase, visits) in [
        (Phase::Attached, 500),
        (Phase::Value, 1700),
        (Phase::AttachedInstall, 0),
        (Phase::AttachedInstall, 780),
        (Phase::Materialize, 1700),
        (Phase::Metadata, 850),
        (Phase::Metadata, 1800),
        (Phase::Finish, 1),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        match import_until(&bytes, Session::new(), clock) {
            Ok(copy) => target = copy,
            Err(e) => assert_eq!(e, TIMEOUT, "{phase:?}"),
        }
        assert_eq!(encode(&target).unwrap(), original, "published at {phase:?}");
        assert_eq!(own(&target, "keep"), Expr::small_integer(11));
    }
}

#[test]
fn failed_partial_and_installed_option_syntax_and_dual_roots_release_iteratively() {
    std::thread::Builder::new()
        .stack_size(MIN_SUPPORTED_NATIVE_STACK_BYTES)
        .spawn(|| {
            let bytes = single(entry(
                0,
                0,
                &[option(0, 1, limits::deep())],
                Some(limits::deep()),
                &[message(b"both", [1, 1], &[limits::deep(), limits::deep()])],
            ));
            for (phase, visits, minimum) in [
                (Phase::Materialize, 208, 32),
                (Phase::AttachedInstall, 3, 111),
                (Phase::AttachedInstall, 4, 222),
                (Phase::Materialize, 990, 366),
                (Phase::DefinitionInstall, 0, 444),
                (Phase::Finish, 0, 444),
            ] {
                teardown::RELEASED.set(0);
                let clock = Deadline::expire_after(phase, visits);
                assert_eq!(
                    import_until(&bytes, Session::new(), clock).err(),
                    Some(TIMEOUT),
                    "{phase:?}"
                );
                assert!(
                    teardown::RELEASED.get() >= minimum,
                    "{phase:?} {visits} released {}",
                    teardown::RELEASED.get()
                );
            }
            roundtrip(&bytes);
        })
        .unwrap()
        .join()
        .unwrap();
}
