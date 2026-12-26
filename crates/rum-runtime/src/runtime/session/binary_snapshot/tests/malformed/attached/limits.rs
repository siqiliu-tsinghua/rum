use super::*;

fn string(n: usize) -> Bytes {
    [vec![1], text(&vec![b'x'; n])].concat()
}

#[test]
fn one_per_owner_counts_toward_the_shared_row_limit_on_save_and_load() {
    const FLAG: &str = "RUM_TEST_V1_METADATA_ROWS";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::attached::limits::one_per_owner_counts_toward_the_shared_row_limit_on_save_and_load",
            FLAG,
            "1",
        );
        return;
    }
    const N: usize = 21846;
    const ROWS: usize = 65536 - (2 * N + 1);
    let name = |i| format!("attached{i:05}");
    let symbols = (0..N).map(|i| named_key(&name(i), 0)).collect::<Vec<_>>();
    let defs = (0..N).map(|i| own_row(i, zero())).collect::<Vec<_>>();
    let mut rows = (0..ROWS).map(|i| attrs(i, 2)).collect::<Vec<_>>();
    let base = pack(&symbols, &[high(0)], &defs);
    let mut s = roundtrip(&attach(base.clone(), &rows));
    assert!(s.attributes[&named(&name(ROWS - 1))].contains(Attribute::HoldAll));
    let next = named(&name(ROWS));
    assert!(!s.attributes.contains_key(&next));
    s.attributes
        .insert(next, AttributeSet::from_attribute(Attribute::HoldAll));
    rows.push(attrs(ROWS, 2));
    reject(&attach(base, &rows), "too many rows");
    assert_eq!(encode(&s), Err("too many rows"));
}

#[test]
fn the_last_delayed_template_can_fill_the_image_exactly() {
    const CAP: usize = 16 * 1024 * 1024;
    let bytes = |n| {
        let call = [
            link(4, 256),
            link(0, 0),
            string(65536).repeat(255),
            string(n),
        ]
        .concat();
        single(entry(0, 0, &[], None, &[message(b"tail", [0, 1], &[call])]))
    };
    let n = CAP - bytes(0).len();
    assert!(n + 1 < 65536);
    let exact = bytes(n);
    assert_eq!(exact.len(), CAP);
    let mut s = roundtrip(&exact);
    let msg = s.message_definitions.values_mut().next().unwrap();
    let Some(Expr::Call { args, .. }) = &mut msg.delayed else {
        panic!("missing delayed call")
    };
    let Some(Expr::Atom(Atom::String(last))) = args.get_mut().unwrap().last_mut() else {
        panic!("missing tail")
    };
    last.push('!');
    assert_eq!(encode(&s), Err("image too large"));
    reject(&bytes(n + 1), "image too large");
}

#[test]
fn full_width_tags_text_integer_magnitudes_and_work_limits_are_inclusive() {
    let with_tag = |n| {
        single(entry(
            0,
            0,
            &[],
            None,
            &[message(&vec![b't'; n], [1, 0], &[zero()])],
        ))
    };
    let mut s = roundtrip(&with_tag(65536));
    reject(&with_tag(65537), "string too long");
    let (mut key, value) = s.message_definitions.pop_first().unwrap();
    key.tag.push('t');
    s.message_definitions.insert(key, value);
    assert_eq!(encode(&s), Err("string too long"));

    let mut s = roundtrip(&single(syntax(string(65536))));
    reject(&single(syntax(string(65537))), "string too long");
    s.syntax_information
        .insert(named("x"), Expr::string("x".repeat(65537)));
    assert_eq!(encode(&s), Err("string too long"));

    let magnitude = |n| [vec![2, 0], text(&vec![255; n])].concat();
    let integer = |n| single(entry(0, 0, &[option(0, 1, magnitude(n))], None, &[]));
    let mut s = roundtrip(&integer(4096));
    reject(&integer(4097), "integer too large");
    s.syntax_information
        .insert(named("x"), Expr::integer(BigInt::from(1) << (4096 * 8)));
    assert_eq!(encode(&s), Err("integer too large"));
    let limited = || {
        let mut s = Session::new();
        s.set_integer_work_limit(1);
        s
    };
    assert!(import(&integer(8), limited()).is_ok());
    assert_eq!(
        import(&integer(9), limited()).err(),
        Some("snapshot integer work limit")
    );
}

pub(super) fn deep() -> Bytes {
    [link(4, 0).repeat(127), zero()].concat()
}

#[test]
fn metadata_depth_obeys_the_format_and_tighter_stack_limits() {
    let exact = single(syntax(deep()));
    let mut s = roundtrip(&exact);
    let old = s.syntax_information.remove(&named("x")).unwrap();
    s.syntax_information
        .insert(named("x"), Expr::call(old, vec![]));
    assert_eq!(encode(&s), Err("expression depth or node limit"));
    reject(
        &single(syntax([link(4, 0), deep()].concat())),
        "expression depth or node limit",
    );
    for (depth, ok) in [(128, true), (127, false), (0, true)] {
        let mut stage = Session::new();
        stage.set_recursion_limit(depth);
        let result = import(&exact, stage);
        if ok {
            assert!(result.is_ok());
        } else {
            assert_eq!(result.err(), Some("expression depth or node limit"));
        }
    }
    let mut stage = Session::new();
    stage.set_native_stack_limit(256 * 1024);
    assert_eq!(
        import(&exact, stage).err(),
        Some("snapshot native stack limit")
    );
}

// Only section 5 mentions the long spelling. A short image can cost
// 128 MiB because the session charges every held symbol occurrence.
fn repeated(n: usize, fill: usize) -> Bytes {
    let value = [link(4, n + 1), link(0, 1).repeat(n + 1), string(fill)].concat();
    let base = pack(
        &[named_key("x", 0), named_key(&"z".repeat(32768), 0)],
        &[high(0)],
        &[own_row(0, zero())],
    );
    attach(
        base,
        &[entry(
            0,
            0x400,
            &[option(1, 1, zero())],
            Some(link(0, 1)),
            &[message(b"both", [1, 1], &[link(0, 1), value])],
        )],
    )
}

#[test]
fn all_five_charged_owners_fit_exactly_at_128_mib_or_a_smaller_active_limit() {
    const MAX: usize = 128 * 1024 * 1024;
    let held = |n| roundtrip(&repeated(n, 0)).current_memory_proxy_bytes_for_test();
    let fixed = held(0);
    let per = held(1) - fixed;
    assert!(per >= 32768);
    for cap in [MAX, 4 * 1024 * 1024] {
        let count = (cap - fixed) / per;
        let fill = (cap - fixed) % per;
        let exact = repeated(count, fill);
        let s = import(&exact, armed(cap)).unwrap();
        assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(cap));
        assert_eq!(s.current_memory_proxy_bytes_for_test(), cap);
        assert_eq!(encode(&s).unwrap(), exact);
        let over = repeated(count, fill + 1);
        assert_eq!(import(&over, armed(cap)).err(), Some(MEMORY));
        if cap == MAX {
            reject(&over, MEMORY);
        }
        for (active, configured) in [(cap, cap - 1), (cap - 1, cap)] {
            let mut stage = armed(active);
            stage.resource_limits.eval_memory_limit = Some(configured);
            assert_eq!(import(&exact, stage).err(), Some(MEMORY));
        }
    }
}

#[test]
fn wide_reverse_options_and_many_tags_preserve_order_and_one_owner_count() {
    const FLAG: &str = "RUM_TEST_V1_WIDE_METADATA";
    if std::env::var_os(FLAG).is_none() {
        isolated(
            "malformed::attached::limits::wide_reverse_options_and_many_tags_preserve_order_and_one_owner_count",
            FLAG,
            "1",
        );
        return;
    }
    const N: usize = 16384;
    let name = |i| format!("option{i:05}");
    let symbols = (0..N).map(|i| named_key(&name(i), 0)).collect::<Vec<_>>();
    let base = pack(&symbols, &[high(0)], &[own_row(0, zero())]);
    let mut options = (0..N)
        .rev()
        .map(|i| option(i, (i % 2) as u8, link(0, i)))
        .collect::<Vec<_>>();
    let templates = (0..N)
        .map(|i| message(name(i).as_bytes(), [1, 0], &[zero()]))
        .collect::<Vec<_>>();
    let wire = |opts: &[Bytes]| attach(base.clone(), &[entry(0, 0, opts, None, &templates)]);
    let s = roundtrip(&wire(&options));
    let owner = named(&name(0));
    assert_eq!(s.message_symbol_counts.len(), 1);
    assert_eq!(s.message_symbol_counts[&owner] as usize, N);
    assert_eq!(s.options[&owner].len(), N);
    for (i, (k, v, delayed)) in (0..N).rev().zip(s.options[&owner].iter()) {
        assert_eq!(*k, named(&name(i)));
        assert_eq!(as_symbol(v), *k);
        assert_eq!(delayed, i % 2 == 1);
    }
    options[N - 1] = option(N - 1, 0, zero());
    reject(&wire(&options), "duplicate option name");
}
