use super::*;
use crate::runtime::SymbolDefinition;
use crate::runtime::session::binary_snapshot::budget::{MEMORY, TIMEOUT};

const IMAGE: usize = 16 * 1024 * 1024;
const ROWS: usize = 65_536;
const NODES: usize = 1_000_000;

fn round_trip(bytes: &[u8]) -> Session {
    let mut stage = Session::new();
    stage.resource_limits.eval_memory_limit = Some(usize::MAX);
    stage.begin_top_level_interrupt_budget();
    let restored = import(bytes, stage).unwrap();
    assert_eq!(encode(&restored).unwrap(), bytes);
    assert_eq!(restored.current_memory_limit, Some(usize::MAX));
    assert_eq!(
        restored.checkpoint_memory_proxy_bytes(),
        Some(restored.current_memory_proxy_bytes_for_test()),
    );
    restored
}

fn own_args(session: &mut Session) -> &mut Vec<Expr> {
    let def = session.definitions.get_mut(&named("x")).unwrap();
    let Some(Expr::Call { args, .. }) = &mut def.own_value else {
        panic!("expected a call")
    };
    args.get_mut().unwrap()
}

#[test]
fn image_limit_counts_the_header_and_section_envelopes_on_both_paths() {
    const TEXT: usize = 65_536;
    let mut value = [link(4, 256), link(0, 0)].concat();
    for _ in 0..255 {
        value.push(1);
        value.extend(text(&[b'a'; TEXT]));
    }
    value.push(1);
    let n = IMAGE - simple(Vec::new()).len() - value.len() - 4;
    assert!(n + 1 < TEXT);
    value.extend(text(&vec![b'b'; n]));
    let bytes = simple(value);
    assert_eq!(bytes.len(), IMAGE);
    let mut restored = round_trip(&bytes);
    let Some(Expr::Atom(Atom::String(last))) = own_args(&mut restored).last_mut() else {
        panic!("expected string tail")
    };
    last.push('c');
    assert_eq!(encode(&restored), Err("image too large"));

    // Keep all three lengths meaningful on the over-limit input.
    let mut over = bytes;
    let tail = over.len() - 4 - 8;
    over.insert(tail, b'c');
    over[tail - n - 4..tail - n].copy_from_slice(&u32le(n + 1));
    let length = over.len() - 8 - 82;
    over[74..78].copy_from_slice(&u32le(length));
    fixed_total(&mut over);
    assert_eq!(over.len(), IMAGE + 1);
    reject(&over, "image too large");
}

#[test]
fn rows_are_summed_across_sections_including_the_high_water_record() {
    const FLAG: &str = "RUM_TEST_V1_MANY_OWNERS";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::caps::rows_are_summed_across_sections_including_the_high_water_record",
            FLAG,
            "1",
        );
        return;
    }
    let owners = ROWS / 2 - 1;
    let names: Vec<_> = (0..owners)
        .map(|i| named_key(&format!("owner{i:05}"), 0))
        .collect();
    let defs: Vec<_> = (0..owners).map(|i| own_row(i, zero())).collect();
    let bytes = pack(&names, &[link(3, 0), high(0)], &defs);
    let mut restored = round_trip(&bytes);
    assert_eq!(restored.definitions.len(), owners);
    assert!(restored.declared_stubs.insert(named("owner00001")));
    assert_eq!(encode(&restored), Err("too many rows"));
    let over = pack(&names, &[link(3, 0), link(3, 1), high(0)], &defs);
    reject(&over, "too many rows");
}

#[test]
fn expanded_node_limit_includes_the_root_and_the_call_head() {
    let wide = |n| simple([link(4, n - 2), link(0, 0).repeat(n - 1)].concat());
    let mut restored = round_trip(&wide(NODES));
    let args = own_args(&mut restored);
    assert_eq!(args.len(), NODES - 2);
    args.push(Expr::small_integer(1));
    assert_eq!(encode(&restored), Err("expression depth or node limit"));
    reject(&wide(NODES + 1), "too many call arguments");
}

#[test]
fn aggregate_node_guard_cannot_be_avoided_by_starting_another_value() {
    let value = [link(4, NODES - 2), link(0, 0).repeat(NODES - 1)].concat();
    let body = [u32le(0), vec![0, 1], value, u32le(1), zero()].concat();
    reject(
        &pack(&[named_key("x", 0)], &[high(0)], &[body]),
        "expression depth or node limit",
    );
}

#[test]
fn positive_target_depth_and_integer_limits_are_inclusive() {
    let with_limits = || {
        let mut stage = Session::new();
        stage.set_recursion_limit(9);
        stage.set_integer_work_limit(1);
        stage
    };
    // 62 numerator bits plus two denominator bits. A 63-bit numerator
    // needs the next word even though both magnitudes fit individually.
    for (top, extra) in [(63, 0), (127, 0), (63, 1)] {
        let mut n = vec![0xff; 8];
        n[7] = top;
        let body = [
            link(4, 0).repeat(8 + extra),
            vec![3, 0],
            text(&n),
            vec![0],
            text(&[2]),
        ]
        .concat();
        let bytes = simple(body);
        let result = import(&bytes, with_limits());
        if extra != 0 {
            assert_eq!(result.err(), Some("expression depth or node limit"));
        } else if top == 127 {
            assert_eq!(result.err(), Some("snapshot integer work limit"));
        } else {
            assert_eq!(encode(&result.unwrap()).unwrap(), bytes);
        }
    }
}

#[test]
fn invalid_accounting_route_stays_invalid_and_baseline_is_inclusive() {
    let bytes = pack(&[], &[high(0)], &[]);
    let stage = || {
        let mut stage = Session::new();
        stage.resource_limits.eval_memory_limit = Some(usize::MAX);
        stage.begin_top_level_interrupt_budget();
        stage
    };
    let mut broken = stage();
    broken.accounting_route.as_mut().unwrap().total_bytes = None;
    assert!(matches!(import(&bytes, broken), Err(MEMORY)));
    let mut exact = stage();
    let baseline = exact.checkpoint_memory_proxy_bytes().unwrap();
    exact.current_memory_limit = Some(baseline);
    let ok = import(&bytes, exact).unwrap();
    assert_eq!(ok.current_memory_limit, Some(baseline));
    assert_eq!(ok.checkpoint_memory_proxy_bytes(), Some(baseline));
    let mut low = stage();
    low.current_memory_limit = Some(baseline - 1);
    assert!(matches!(import(&bytes, low), Err(MEMORY)));
}

#[test]
fn many_guards_use_the_node_budget_and_expire_in_the_materializer() {
    let count = 100_000;
    let guards = link(0, 0).repeat(count);
    let row = [u32le(0), vec![0, 1], zero(), u32le(count), guards].concat();
    let bytes = pack(&[named_key("x", 0)], &[high(0)], &[row]);
    let deadline = Deadline::expire_after(Phase::Materialize, 80_000);
    assert!(matches!(
        import_until(&bytes, Session::new(), deadline),
        Err(TIMEOUT)
    ));
    let restored = round_trip(&bytes);
    assert_eq!(
        restored.definitions[&named("x")].own_value_guards().len(),
        count
    );
}

#[test]
fn encoding_counts_shared_subtrees_in_each_position() {
    let shared = Expr::call(Expr::small_integer(1), vec![Expr::small_integer(0); 998]);
    let value = Expr::call(Expr::small_integer(1), vec![shared; 1000]);
    let mut session = Session::new();
    session
        .definitions
        .insert(named("x"), SymbolDefinition::with_own_value(value));
    assert_eq!(encode(&session), Err("expression depth or node limit"));
}

#[test]
fn integer_work_and_native_stack_can_tighten_import() {
    let mut stage = Session::new();
    stage.set_integer_work_limit(1);
    let integer = |n| simple([vec![2, 0], text(&vec![255; n])].concat());
    let accepted = integer(8);
    assert_eq!(
        encode(&import(&accepted, stage).unwrap()).unwrap(),
        accepted
    );
    let mut stage = Session::new();
    stage.set_integer_work_limit(1);
    assert_eq!(
        import(&integer(9), stage).err(),
        Some("snapshot integer work limit")
    );
    let mut stage = Session::new();
    stage.set_integer_work_limit(1);
    let ratio = simple([vec![3, 0], text(&[255; 8]), vec![0], text(&[2])].concat());
    assert_eq!(
        import(&ratio, stage).err(),
        Some("snapshot integer work limit")
    );
    let mut stage = Session::new();
    stage.set_native_stack_limit(1);
    let bytes = simple([link(4, 0).repeat(127), zero()].concat());
    assert_eq!(
        import(&bytes, stage).err(),
        Some("snapshot native stack limit")
    );
}

#[test]
fn each_rational_magnitude_and_each_symbol_text_field_has_its_own_limit() {
    let ratio = |n, d| {
        let mut denominator = vec![0; d];
        denominator[d - 1] = 128;
        simple([vec![3, 1], text(&vec![255; n]), vec![0], text(&denominator)].concat())
    };
    round_trip(&ratio(4096, 4096));
    reject(&ratio(4097, 4096), "integer too large");
    reject(&ratio(4096, 4097), "integer too large");

    let key = |c, n| {
        let mut context = vec![b'C'; c];
        context[c - 1] = b'`';
        let symbol = [text(&context), text(&vec![b'n'; n]), vec![0; 9]].concat();
        pack(&[symbol], &[high(0)], &[own_row(0, zero())])
    };
    round_trip(&key(65_536, 65_536));
    reject(&key(65_537, 65_536), "string too long");
    reject(&key(65_536, 65_537), "string too long");
}
