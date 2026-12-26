use super::*;
use crate::runtime::session::binary_snapshot::budget::MEMORY;
use crate::runtime::{SymbolDefinition, system_expr};

fn args(value: &mut Expr) -> &mut Vec<Expr> {
    let Expr::Call { args, .. } = value else {
        panic!("expected call")
    };
    args.get_mut().unwrap()
}

fn initializer(s: &mut Session) -> &mut Expr {
    &mut args(&mut args(&mut s.sealed_units[0].held_wrapper)[2])[1]
}

#[test]
fn unit_records_share_the_aggregate_section_row_limit() {
    // Four system keys, two source keys, one high water record, then
    // two target keys and one unit record per registration.
    const N: usize = (65_536 - 7) / 3;
    let mut f = Frame::with(zero());
    f.names.truncate(2);
    f.units.clear();
    let system_start = 2 + 2 * N;
    let declaration = call(system_start + 2, &[call(system_start + 1, &[symbol(0)])]);
    let form = call(system_start + 3, &[symbol(1), zero()]);
    for i in 0..N {
        let ctx = format!("P{i:05}`");
        f.names.push(named_in(&ctx, "exposed"));
        f.names.push(slot(&format!("{ctx}Private`"), "hidden", i));
        let wrapper = call(
            system_start,
            &[string(&ctx), declaration.clone(), form.clone()],
        );
        f.units.push(unit(
            &ctx,
            &[2 * i + 2],
            &[],
            &[("hidden", 2 * i + 3)],
            wrapper,
        ));
    }
    f.names
        .extend(["DefinePackage", "List", "Public", "Set"].map(system));
    assert_eq!(f.names.len() + f.units.len() + f.namespace.len(), 65_536);
    let mut s = roundtrip(&f.bytes());
    assert_eq!(s.sealed_units.len(), N);
    assert_eq!(s.next_source_unit_epoch, N as u64);
    f.rows.push(own_row(2, zero()));
    reject(&f.bytes(), "too many rows");
    s.definitions.insert(
        Symbol::new("P00000`", "exposed"),
        SymbolDefinition::with_own_value(Expr::small_integer(0)),
    );
    assert_eq!(encode(&s), Err("too many rows"));
}

#[test]
fn expanded_wrapper_and_definitions_use_one_node_count() {
    // DefinePackage, context, Public[{exposed}], Set[hidden, List[...]]
    // cost thirteen nodes including the call heads, before List's args.
    fn wide(n: usize) -> Frame {
        let arity = n - 13;
        let mut f = Frame::with([link(4, arity), symbol(5), symbol(8).repeat(arity)].concat());
        f.names.push(system("True"));
        f
    }
    const N: usize = 1_000_000;
    let mut f = wide(N);
    let mut s = roundtrip(&f.bytes());
    assert_eq!(args(initializer(&mut s)).len(), N - 13);
    f.rows.push(own_row(2, zero()));
    reject(&f.bytes(), "expression depth or node limit");
    let public = s.sealed_units[0].public[0];
    s.definitions.insert(
        public,
        SymbolDefinition::with_own_value(Expr::small_integer(0)),
    );
    assert_eq!(encode(&s), Err("expression depth or node limit"));
    s.definitions.remove(&public);
    args(initializer(&mut s)).push(system_expr("True"));
    assert!(encode(&s).is_err());
    reject(&wide(N + 1).bytes(), "too many call arguments");
}

pub(super) fn deep(layers: usize) -> Bytes {
    let body = [[link(4, 1), symbol(5)].concat().repeat(layers), zero()].concat();
    Frame::with(body).bytes()
}

#[test]
fn held_wrapper_uses_the_image_depth_and_target_limits() {
    let bytes = deep(125);
    let mut s = roundtrip(&bytes);
    reject(&deep(126), "expression depth or node limit");
    let value = initializer(&mut s);
    *value = Expr::call(system_expr("List"), vec![value.clone()]);
    assert_eq!(encode(&s), Err("expression depth or node limit"));
    let mut stage = Session::new();
    stage.set_recursion_limit(127);
    assert_eq!(
        import(&bytes, stage).err(),
        Some("expression depth or node limit")
    );
    let mut stage = Session::new();
    stage.set_recursion_limit(128);
    assert!(import(&bytes, stage).is_ok());
    let mut stage = Session::new();
    stage.set_native_stack_limit(256 * 1024);
    assert_eq!(
        import(&bytes, stage).err(),
        Some("snapshot native stack limit")
    );
}

#[test]
fn text_integer_and_integer_work_limits_apply_inside_wrappers() {
    let string_image = |n| Frame::with(string(&"x".repeat(n))).bytes();
    let mut s = roundtrip(&string_image(65536));
    reject(&string_image(65537), "string too long");
    *initializer(&mut s) = Expr::string("x".repeat(65537));
    assert_eq!(encode(&s), Err("string too long"));
    let integer_image = |n| Frame::with([vec![2, 0], text(&vec![0xff; n])].concat()).bytes();
    let mut s = roundtrip(&integer_image(4096));
    reject(&integer_image(4097), "integer too large");
    *initializer(&mut s) = Expr::integer(BigInt::from(1) << (4096 * 8));
    assert_eq!(encode(&s), Err("integer too large"));
    let limited = || {
        let mut stage = Session::new();
        stage.set_integer_work_limit(1);
        stage
    };
    assert!(import(&integer_image(8), limited()).is_ok());
    assert_eq!(
        import(&integer_image(9), limited()).err(),
        Some("snapshot integer work limit")
    );
}

// The former public delayed value exists only in the held registration.
// Its symbol occurrences must be charged even though the live public
// definition was cleared and no private rule copies this part of the tree.
fn repeated(n: usize, fill: usize) -> Bytes {
    let mut f = Frame::with(zero());
    f.names.push(system("SetDelayed"));
    f.names.push(named_in("Wide`", &"w".repeat(32768)));
    let body = [
        link(4, n + 1),
        symbol(9),
        symbol(9).repeat(n),
        string(&"!".repeat(fill)),
    ]
    .concat();
    f.units[0] = record(call(
        4,
        &[
            string("Pkg`"),
            public(),
            call(7, &[symbol(1), zero()]),
            call(8, &[symbol(0), body]),
        ],
    ));
    f.bytes()
}

#[test]
fn held_registration_is_charged_to_the_128_mib_cap_to_the_byte() {
    const CAP: usize = 128 * 1024 * 1024;
    let held = |count| roundtrip(&repeated(count, 0)).current_memory_proxy_bytes_for_test();
    let fixed = held(0);
    let per = held(1) - fixed;
    let count = (CAP - fixed) / per;
    let remainder = (CAP - fixed) % per;
    let exact = repeated(count, remainder);
    let s = roundtrip(&exact);
    assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(CAP));
    assert_eq!(s.current_memory_proxy_bytes_for_test(), CAP);
    assert!(!s.definitions.contains_key(&s.sealed_units[0].public[0]));
    let over = repeated(count, remainder + 1);
    reject(&over, MEMORY);
    for (active, configured) in [(CAP - 1, CAP), (CAP, CAP - 1)] {
        let mut stage = armed(active);
        stage.resource_limits.eval_memory_limit = Some(configured);
        assert_eq!(import(&exact, stage).err(), Some(MEMORY));
    }
}
