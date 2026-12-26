//! Section 3 fixtures are built independently of the product encoder.
//! A minimal unit has one declared export and one literal private slot.

use super::*;

mod attached;
mod limits;
mod links;
mod staging;

fn named_in(context: &str, name: &str) -> Bytes {
    [text(context.as_bytes()), text(name.as_bytes()), vec![0; 9]].concat()
}

fn system(name: &str) -> Bytes {
    named_in("System`", name)
}

fn slot(context: &str, name: &str, rank: usize) -> Bytes {
    [
        text(context.as_bytes()),
        text(name.as_bytes()),
        link(2, rank),
    ]
    .concat()
}

fn string(value: &str) -> Bytes {
    [vec![1], text(value.as_bytes())].concat()
}

fn symbol(i: usize) -> Bytes {
    link(0, i)
}

fn call(head: usize, args: &[Bytes]) -> Bytes {
    [link(4, args.len()), symbol(head), args.concat()].concat()
}

fn unit(
    context: &str,
    public: &[usize],
    scope: &[usize],
    private: &[(&str, usize)],
    wrapper: Bytes,
) -> Bytes {
    let mut bytes = text(context.as_bytes());
    for tier in [public, scope] {
        bytes.extend(u32le(tier.len()));
        for &i in tier {
            bytes.extend(u32le(i));
        }
    }
    bytes.extend(u32le(private.len()));
    for &(name, i) in private {
        bytes.extend(text(name.as_bytes()));
        bytes.extend(u32le(i));
    }
    bytes.extend(wrapper);
    bytes
}

struct Frame {
    names: Vec<Bytes>,
    namespace: Vec<Bytes>,
    units: Vec<Bytes>,
    rows: Vec<Bytes>,
}

impl Frame {
    fn bytes(&self) -> Bytes {
        let mut bytes = [
            b"\xffRUMSNAP\x01\0\0\0\0\0\0\0".to_vec(),
            table(&self.names),
            table(&self.namespace),
            table(&self.units),
            table(&self.rows),
            table(&[]),
        ]
        .concat();
        fixed_total(&mut bytes);
        bytes
    }

    fn with(value: Bytes) -> Self {
        Self {
            names: vec![
                named_key("exposed", 0),
                named_key("hidden", 0),
                named_in("Pkg`", "exposed"),
                slot("Pkg`Private`", "hidden", 0),
                system("DefinePackage"),
                system("List"),
                system("Public"),
                system("Set"),
            ],
            namespace: vec![high(0)],
            units: vec![record(wrapper(value))],
            rows: vec![],
        }
    }
}

fn public() -> Bytes {
    call(6, &[call(5, &[symbol(0)])])
}

fn wrapper(value: Bytes) -> Bytes {
    call(4, &[string("Pkg`"), public(), call(7, &[symbol(1), value])])
}

fn record(wrapper: Bytes) -> Bytes {
    unit("Pkg`", &[2], &[], &[("hidden", 3)], wrapper)
}

fn armed(limit: usize) -> Session {
    let mut stage = Session::new();
    stage.resource_limits.eval_memory_limit = Some(limit);
    stage.begin_top_level_interrupt_budget();
    stage
}

fn roundtrip(bytes: &[u8]) -> Session {
    let s = import(bytes, armed(usize::MAX)).unwrap();
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&s).unwrap(), bytes);
    s
}

#[test]
fn computed_heads_can_evaluate_conditions_even_inside_a_pattern() {
    use super::hostile::{EFFECTS, instrumented};
    let mut control = instrumented();
    eval(
        &mut control,
        r#"DefinePackage["Pkg`", Public[{exposed}], hidden[_ /; SnapshotProbe[]][] := 0]"#,
    );
    // Ordinary registration actually ran the probe while preparing the
    // head. There is no static default for the snapshot path to infer.
    assert_eq!(EFFECTS.replace(0), 1);
    assert_eq!(encode(&control).err(), Some("dynamic package lhs"));
    let mut f = Frame::with(zero());
    f.names.truncate(4);
    f.names.extend(
        [
            "Blank",
            "Condition",
            "DefinePackage",
            "List",
            "Public",
            "SetDelayed",
            "SnapshotProbe",
        ]
        .map(system),
    );
    let condition = call(5, &[call(4, &[]), call(10, &[])]);
    let lhs = [link(4, 0), call(1, &[condition])].concat();
    f.units[0] = record(call(
        6,
        &[
            string("Pkg`"),
            call(8, &[call(7, &[symbol(0)])]),
            call(9, &[lhs, zero()]),
        ],
    ));
    assert_eq!(
        import(&f.bytes(), instrumented()).err(),
        Some("dynamic package lhs")
    );
    assert_eq!(EFFECTS.get(), 0);
}

#[test]
fn literal_unit_golden_is_an_actual_registration_with_a_resettable_slot() {
    let bytes = Frame::with(zero()).bytes();
    let mut source = crate::runtime::test_builtins::session_with_test_control_builtins();
    eval(
        &mut source,
        r#"DefinePackage["Pkg`", Public[{exposed}], hidden = 0]"#,
    );
    assert_eq!(encode(&source).unwrap(), bytes);
    let restored = roundtrip(&bytes);
    let unit = &restored.sealed_units[0];
    assert_eq!(unit.held_wrapper, source.sealed_units[0].held_wrapper);
    assert_eq!(unit.public, [Symbol::new("Pkg`", "exposed")]);
    assert!(unit.package_scope.is_empty());
    let hidden = unit.private_index["hidden"];
    assert_ne!(hidden, source.sealed_units[0].private_index["hidden"]);
    assert_eq!(
        restored.definition_own_value(&hidden),
        Some(Expr::small_integer(0))
    );
    for end in 0..bytes.len() {
        assert!(import(&bytes[..end], Session::new()).is_err(), "{end}");
    }
}
