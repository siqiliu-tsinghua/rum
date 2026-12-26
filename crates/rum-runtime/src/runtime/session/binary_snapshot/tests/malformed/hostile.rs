use super::*;
use crate::runtime::kernel_api::{
    BoundedDestruction, BuiltinSpec, ClosurePrintSink, EntropyError, EntropyProvider,
    EntropySource, EvalError, FileIo, FileIoError, FileIoProvider, FileProbe, FileWriteMode,
    MemoryGrowthContract,
};
use crate::runtime::session::binary_snapshot::budget::{MEMORY, TIMEOUT};
use crate::runtime::test_builtins::session_with_test_control_builtins;
use crate::runtime::{MIN_SUPPORTED_NATIVE_STACK_BYTES, SharedArgs};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::result::Result as Outcome;

thread_local! {
    pub(super) static EFFECTS: Cell<u8> = const { Cell::new(0) };
}

fn record(bit: u8) {
    EFFECTS.set(EFFECTS.get() | bit);
}

fn probe(_: &mut Session, _: &Expr, _: &SharedArgs) -> Outcome<Expr, EvalError> {
    record(1);
    Ok(Expr::small_integer(42))
}

struct Hooks;
impl BoundedDestruction for Hooks {}

impl EntropySource for Hooks {
    fn fill(&self, buf: &mut [u8]) -> Outcome<(), EntropyError> {
        record(2);
        buf.fill(0);
        Ok(())
    }
}

impl FileIo for Hooks {
    fn read_to_string(&self, _: &Path) -> Outcome<String, FileIoError> {
        record(4);
        Ok(String::new())
    }
    fn list_dir(&self, _: &Path) -> Outcome<Vec<PathBuf>, FileIoError> {
        record(4);
        Ok(Vec::new())
    }
    fn probe(&self, _: &Path) -> FileProbe {
        record(4);
        FileProbe::missing()
    }
    fn write_string(&self, _: &Path, _: &str, _: FileWriteMode) -> Outcome<(), FileIoError> {
        record(4);
        Ok(())
    }
}

pub(super) fn instrumented() -> Session {
    let mut s = session_with_test_control_builtins();
    s.register_builtin(BuiltinSpec::ordinary(
        "SnapshotProbe",
        "Observe evaluation during import.",
        probe,
        MemoryGrowthContract::NonAmplifying,
    ));
    s.set_entropy_source(Some(EntropyProvider::new(Hooks)));
    s.set_file_io(Some(FileIoProvider::new(Hooks)));
    s.set_print_sink(Box::new(ClosurePrintSink::assert_bounded_destruction(
        |_| record(8),
    )));
    s
}

fn system(name: &str) -> Bytes {
    [text(b"System`"), text(name.as_bytes()), vec![0; 9]].concat()
}

#[test]
fn many_guarded_rules_never_call_host_hooks_or_evaluate_guest_terms() {
    let mut control = instrumented();
    eval(&mut control, "Print[SnapshotProbe[]]");
    control.entropy_source().unwrap().fill(&mut [0; 8]).unwrap();
    control.file_io().unwrap().probe(Path::new("probe.rum"));
    assert_eq!(EFFECTS.replace(0), 15);

    // Both the immediate rhs and the guard are data, even on the last row.
    let names = [
        named_key("f", 0),
        system("Get"),
        system("InputString"),
        system("Print"),
        system("SnapshotProbe"),
    ];
    let call = |i| [link(4, 0), link(0, i)].concat();
    let rhs = [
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
    let n = 8192;
    let rows: Vec<_> = (0..n)
        .map(|i| {
            [
                u32le(0),
                vec![2, 0],
                link(4, 1),
                link(0, 0),
                vec![1],
                text(i.to_string().as_bytes()),
                rhs.clone(),
                u32le(1),
                call(4),
            ]
            .concat()
        })
        .collect();
    let bytes = pack(&names, &[high(0)], &rows);
    for (phase, count) in [
        (Phase::DefinitionInstall, n - 1),
        (Phase::Index, n - 1),
        (Phase::Finish, 0),
    ] {
        let clock = Deadline::expire_after(phase, count);
        assert_eq!(
            import_until(&bytes, instrumented(), clock).err(),
            Some(TIMEOUT),
            "{phase:?}"
        );
        assert_eq!(EFFECTS.get(), 0);
    }
    let mut restored = import(&bytes, instrumented()).unwrap();
    assert_eq!(restored.definitions[&named("f")].down_values.len(), n);
    assert!(restored.pending_input_request().is_none());
    assert!(restored.pending_suspension.is_none());
    assert!(restored.messages.is_empty());
    assert!(restored.take_prints().is_empty());
    assert_eq!(encode(&restored).unwrap(), bytes);
    assert_eq!(EFFECTS.get(), 0);
}

fn rule(arg: Bytes) -> Bytes {
    [
        u32le(0),
        vec![2, 1],
        link(4, 1),
        link(0, 0),
        arg,
        zero(),
        u32le(0),
    ]
    .concat()
}

#[test]
fn deeply_nested_matchers_unwind_on_the_minimum_supported_worker_stack() {
    std::thread::Builder::new()
        .stack_size(MIN_SUPPORTED_NATIVE_STACK_BYTES)
        .spawn(|| {
            for head in ["Except", "g"] {
                let name = if head == "g" {
                    named_key(head, 0)
                } else {
                    system(head)
                };
                let arg = [[link(4, 1), link(0, 1)].concat().repeat(126), zero()].concat();
                let bytes = pack(&[named_key("f", 0), name], &[high(0)], &[rule(arg)]);
                for (phase, visits) in [
                    (Phase::Materialize, 300),
                    (Phase::Matcher, 120),
                    (Phase::Finish, 0),
                ] {
                    teardown::RETIRED.set(0);
                    teardown::RELEASED.set(0);
                    let clock = Deadline::expire_after(phase, visits);
                    assert_eq!(
                        import_until(&bytes, Session::new(), clock).err(),
                        Some(TIMEOUT),
                        "{phase:?}"
                    );
                    assert!(
                        teardown::RELEASED.get() > 16,
                        "no deep calls released at {phase:?}"
                    );
                    if phase != Phase::Materialize {
                        assert!(
                            teardown::RETIRED.get() > 16,
                            "no deep matcher dismantled at {phase:?}"
                        );
                    }
                }
                let restored = import(&bytes, Session::new()).unwrap();
                assert_eq!(encode(&restored).unwrap(), bytes);
                let mut tight = Session::new();
                tight.set_native_stack_limit(256 * 1024);
                assert_eq!(
                    import(&bytes, tight).err(),
                    Some("snapshot native stack limit")
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn valid_wide_matchers_and_large_atom_batches_are_bounded() {
    // The wire fits, but a million matcher argument slots do not.
    let n = 1_000_000 - 5;
    let arg = [link(4, n), link(0, 0).repeat(n + 1)].concat();
    let bytes = pack(&[named_key("f", 0)], &[high(0)], &[rule(arg)]);
    assert!(matches!(
        import(&bytes, instrumented()),
        Err(MEMORY | TIMEOUT)
    ));
    assert_eq!(EFFECTS.get(), 0);

    for atom in [
        [vec![1], text(&[b'a'; 65536])].concat(),
        [vec![2, 0], text(&[255; 4096])].concat(),
    ] {
        let bytes = simple([link(4, 128), link(0, 0), atom.repeat(128)].concat());
        let mut tight = Session::new();
        tight.resource_limits.eval_memory_limit = Some(256 * 1024);
        assert!(matches!(import(&bytes, tight), Err(MEMORY)));
        let restored = import(&bytes, Session::new()).unwrap();
        assert_eq!(encode(&restored).unwrap(), bytes);
    }
}
