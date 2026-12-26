use super::*;
use crate::runtime::session::binary_snapshot::budget::{MEMORY, TIMEOUT};

fn system(name: &str) -> Bytes {
    [text(b"System`"), text(name.as_bytes()), vec![0; 9]].concat()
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
fn repeated_implicit_defaults_are_charged_before_copying_the_head() {
    // A 64 KiB string head is copied for each implicit default. The held
    // definition remains small even as the compiled matcher grows.
    let bytes = |n| {
        let optional = [link(4, 1), link(0, 1), zero()].concat();
        let arg = [
            link(4, n),
            vec![1],
            text(&[b'h'; 65536]),
            optional.repeat(n),
        ]
        .concat();
        pack(
            &[named_key("f", 0), system("Optional")],
            &[high(0)],
            &[rule(arg)],
        )
    };
    let stage = || {
        let mut stage = Session::new();
        stage.resource_limits.eval_memory_limit = Some(4 * 1024 * 1024);
        stage
    };
    let small = bytes(4);
    assert_eq!(encode(&import(&small, stage()).unwrap()).unwrap(), small);
    let big = bytes(100);
    assert!(matches!(import(&big, stage()), Err(MEMORY)));
    // More than 128 MiB of copies from less than 128 KiB on the wire.
    let hostile = bytes(2049);
    assert!(hostile.len() < 128 * 1024);
    assert!(matches!(import(&hostile, Session::new()), Err(MEMORY)));
}

#[test]
fn expiry_inside_each_import_phase_cannot_publish_a_partial_session() {
    use Phase::*;
    let bytes = pack(
        &[named_key("f", 0), named_key("g", 0), named_key("s", 0)],
        &[link(2, 1), link(3, 2), high(0)],
        &[rule(
            [link(4, 128), link(0, 0), zero().repeat(128)].concat(),
        )],
    );
    assert_eq!(
        encode(&import(&bytes, Session::new()).unwrap()).unwrap(),
        bytes
    );
    let mut target = Session::new();
    eval(&mut target, "keep = 11");
    let original = encode(&target).unwrap();
    for (phase, visits) in [
        (Baseline, 2),
        (Symbols, 2),
        (Namespace, 2),
        (Value, 70),
        (Validate, 3),
        (Dispatch, 60),
        (Remap, 1),
        (Intern, 1),
        (NamespaceInstall, 2),
        (Materialize, 60),
        (DefinitionInstall, 2),
        (Normalize, 60),
        (Inspect, 60),
        (Matcher, 60),
        (Index, 60),
        (Metadata, 1),
        (Finish, 1),
    ] {
        let clock = Deadline::expire_after(phase, visits);
        match import_until(&bytes, Session::new(), clock) {
            Ok(s) => target = s,
            Err(error) => assert_eq!(error, TIMEOUT, "{phase:?}"),
        }
        assert_eq!(encode(&target).unwrap(), original, "published at {phase:?}");
    }
}

#[test]
fn expiry_before_the_first_byte_wins_even_on_a_malformed_image() {
    let mut deadline = Deadline::start().unwrap();
    deadline.until = std::time::Instant::now();
    assert!(matches!(
        import_until(&[], Session::new(), deadline),
        Err(TIMEOUT)
    ));
}

#[test]
fn rebuilding_many_existing_message_counts_observes_the_deadline() {
    use crate::runtime::{MessageDefinition, MessageNameKey};
    let stage = || {
        let mut stage = Session::new();
        for i in 0..512 {
            let key = MessageNameKey {
                symbol: named("f"),
                tag: format!("tag{i}"),
            };
            stage.message_definitions.insert(
                key,
                MessageDefinition {
                    immediate: Some(Expr::small_integer(i)),
                    delayed: None,
                },
            );
        }
        stage.resource_limits.eval_memory_limit = Some(16 * 1024 * 1024);
        stage.begin_top_level_interrupt_budget();
        stage
    };
    let bytes = pack(&[], &[high(0)], &[]);
    let clock = Deadline::expire_after(Phase::Metadata, 500);
    assert_eq!(import_until(&bytes, stage(), clock).err(), Some(TIMEOUT));
    let restored = import(&bytes, stage()).unwrap();
    assert_eq!(restored.message_symbol_counts[&named("f")], 512);
    assert_eq!(
        restored.checkpoint_memory_proxy_bytes(),
        Some(restored.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&restored).unwrap(), bytes);
}

#[test]
fn large_rule_identity_hashes_and_duplicate_checks_are_interruptible() {
    let guards = 16_384;
    let row = [
        u32le(0),
        vec![2, 1],
        link(4, 0),
        link(0, 0),
        zero(),
        u32le(guards),
        link(0, 0).repeat(guards),
    ]
    .concat();
    let bytes = pack(&[named_key("f", 0)], &[high(0)], &[row.clone(), row]);
    reject(&bytes, "duplicate rule identity");
    // The LHS and its head add two tokens. Stop first in the hash of
    // the first row, then during exact equality after both hashes.
    for visits in [guards / 2, (guards + 2) * 2 + guards / 2] {
        let deadline = Deadline::expire_after(Phase::Identity, visits);
        assert_eq!(
            import_until(&bytes, Session::new(), deadline).err(),
            Some(TIMEOUT),
            "{visits}"
        );
    }
}

#[test]
fn rational_validation_and_construction_observe_the_original_clock() {
    let bytes = simple([vec![3, 0], text(&[5]), vec![0], text(&[2])].concat());
    assert_eq!(
        encode(&import(&bytes, Session::new()).unwrap()).unwrap(),
        bytes
    );
    for visits in 0..4 {
        let deadline = Deadline::expire_after(Phase::Number, visits);
        assert_eq!(
            import_until(&bytes, Session::new(), deadline).err(),
            Some(TIMEOUT),
            "{visits}"
        );
    }
}

#[test]
fn orderless_cross_products_obey_the_integer_work_limit() {
    // Each literal fits one 64-bit word but (2^64 - 1) * 2 needs two.
    let sum = [
        link(4, 2),
        link(0, 1),
        vec![2, 0],
        text(&[255; 8]),
        vec![3, 0],
        text(&[1]),
        vec![0],
        text(&[2]),
    ]
    .concat();
    let bytes = pack(
        &[named_key("f", 0), system("Plus")],
        &[high(0)],
        &[rule(sum)],
    );
    let mut allowed = Session::new();
    allowed.set_integer_work_limit(2);
    assert_eq!(encode(&import(&bytes, allowed).unwrap()).unwrap(), bytes);
    let mut tight = Session::new();
    tight.set_integer_work_limit(1);
    assert_eq!(
        import(&bytes, tight).err(),
        Some("snapshot integer work limit")
    );
}
