//! Independent section 5 records, also used on the sealed-unit fixtures.

use super::*;
mod limits;
mod staging;
use crate::runtime::{
    Attribute, AttributeSet, MessageNameKey,
    session::binary_snapshot::budget::{MEMORY, TIMEOUT},
};

pub(super) fn attach(mut image: Bytes, records: &[Bytes]) -> Bytes {
    assert_eq!(&image[image.len() - 8..], &[0; 8]);
    image.truncate(image.len() - 8);
    image.extend(table(records));
    fixed_total(&mut image);
    image
}

pub(super) fn option(name: usize, delay: u8, value: Bytes) -> Bytes {
    [u32le(name), vec![delay], value].concat()
}

pub(super) fn message(tag: &[u8], mask: [u8; 2], values: &[Bytes]) -> Bytes {
    [text(tag), mask.to_vec(), values.concat()].concat()
}

pub(super) fn entry(
    owner: usize,
    bits: u16,
    options: &[Bytes],
    syntax: Option<Bytes>,
    templates: &[Bytes],
) -> Bytes {
    [
        u32le(owner),
        bits.to_le_bytes().to_vec(),
        u32le(options.len()),
        options.concat(),
        vec![u8::from(syntax.is_some())],
        syntax.unwrap_or_default(),
        u32le(templates.len()),
        templates.concat(),
    ]
    .concat()
}

fn attrs(owner: usize, bits: u16) -> Bytes {
    entry(owner, bits, &[], None, &[])
}

fn syntax(value: Bytes) -> Bytes {
    entry(0, 0, &[], Some(value), &[])
}

fn single(record: Bytes) -> Bytes {
    attach(simple(zero()), &[record])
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

fn duo(rows: &[Bytes]) -> Bytes {
    attach(
        pack(
            &[named_key("a", 0), named_key("b", 0)],
            &[high(0)],
            &[own_row(0, zero()), own_row(1, zero())],
        ),
        rows,
    )
}

fn rich() -> Bytes {
    let string = [vec![1], text(b"first")].concat();
    entry(
        0,
        0xfff3,
        &[option(1, 1, link(0, 0)), option(0, 0, zero())],
        Some(link(0, 1)),
        &[
            message(b"", [1, 0], &[zero()]),
            message(b"a", [0, 1], &[link(0, 1)]),
            message("λ + !".as_bytes(), [1, 1], &[string, link(0, 0)]),
        ],
    )
}

#[test]
fn golden_pins_field_widths_owner_order_flags_keys_and_storage_order() {
    let image = duo(&[
        rich(),
        entry(
            1,
            4,
            &[option(1, 0, zero())],
            None,
            &[message(b"a", [1, 0], &[zero()])],
        ),
    ]);
    let s = roundtrip(&image);
    let a = named("a");
    let b = named("b");
    for attr in crate::runtime::metadata::ALL_ATTRIBUTES {
        assert_eq!(
            s.attributes[&a].contains(attr),
            !matches!(attr, Attribute::HoldFirst | Attribute::HoldRest)
        );
    }
    assert_eq!(
        s.attributes[&b],
        AttributeSet::from_attribute(Attribute::HoldFirst)
    );
    let mut options = s.options[&a].iter();
    assert_eq!(
        options.next(),
        Some((&b, &Expr::Atom(Atom::Symbol(a)), true))
    );
    assert_eq!(options.next(), Some((&a, &Expr::small_integer(0), false)));
    assert!(options.next().is_none());
    assert_eq!(s.options[&b].len(), 1);
    assert_eq!(as_symbol(&s.syntax_information[&a]), b);
    assert_eq!(s.message_symbol_counts[&a], 3);
    assert_eq!(s.message_symbol_counts[&b], 1);
    let get = |tag: &str| {
        &s.message_definitions[&MessageNameKey {
            symbol: a,
            tag: tag.into(),
        }]
    };
    assert_eq!(get("").immediate, Some(Expr::small_integer(0)));
    assert!(get("").delayed.is_none());
    assert!(get("a").immediate.is_none());
    assert_eq!(get("a").delayed, Some(Expr::Atom(Atom::Symbol(b))));
    assert_eq!(get("λ + !").immediate, Some(Expr::string("first")));
    assert_eq!(get("λ + !").delayed, Some(Expr::Atom(Atom::Symbol(a))));
}

#[test]
fn counts_order_duplicates_flags_tags_and_links_are_checked_per_owner() {
    for second in [0, 1] {
        reject(
            &duo(&[attrs(1, 1), attrs(second, 2)]),
            "unsorted or duplicate metadata owner",
        );
    }
    reject(&single(attrs(0, 0)), "empty metadata record");
    reject(&single(attrs(1, 1)), "invalid symbol link");
    for bits in [6, 10, 12, 14, 0xffff] {
        reject(&single(attrs(0, bits)), "invalid attribute mask");
    }
    let opts = |xs: &[Bytes]| entry(0, 0, xs, None, &[]);
    let msgs = |xs: &[Bytes]| entry(0, 0, &[], None, xs);
    reject(
        &duo(&[opts(&[option(1, 0, zero()), option(1, 1, zero())])]),
        "duplicate option name",
    );
    reject(
        &single(opts(&[option(9, 0, zero())])),
        "invalid option name link",
    );
    reject(&single(opts(&[option(0, 2, zero())])), "invalid boolean");
    for row in [
        opts(&[option(0, 0, link(0, 1))]),
        syntax(link(0, 1)),
        msgs(&[message(b"tag", [1, 1], &[link(0, 1), zero()])]),
        msgs(&[message(b"tag", [1, 1], &[zero(), link(0, 1)])]),
    ] {
        reject(&single(row), "invalid value symbol link");
    }
    for second in [b"x", b"z"] {
        reject(
            &single(msgs(&[
                message(b"z", [1, 0], &[zero()]),
                message(second, [0, 1], &[zero()]),
            ])),
            "unsorted or duplicate message tag",
        );
    }
    reject(
        &single(msgs(&[message(&[255], [1, 0], &[zero()])])),
        "invalid UTF-8",
    );
    reject(
        &single(msgs(&[message(b"empty", [0, 0], &[])])),
        "missing message template",
    );
    for flags in [[1, 2], [2, 1]] {
        reject(
            &single(msgs(&[message(b"x", flags, &[zero()])])),
            "invalid boolean",
        );
    }
    let mut row = attrs(0, 1);
    row[10] = 2;
    reject(&single(row), "invalid boolean");
    for (offset, error) in [(6, "invalid option count"), (11, "invalid message count")] {
        let mut row = attrs(0, 1);
        row[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        reject(&single(row), error);
    }
    reject(&single(syntax(vec![5])), "unknown value tag");
}

#[test]
fn each_record_truncation_including_missing_presence_bytes_and_trailing_data_fails() {
    let row = rich();
    let valid = duo(&[row.clone(), attrs(1, 8)]);
    roundtrip(&valid);
    for end in 0..row.len() {
        assert!(
            import(&duo(&[row[..end].to_vec()]), Session::new()).is_err(),
            "record prefix {end}"
        );
    }
    let mut extra = row;
    extra.push(0);
    reject(&duo(&[extra]), "trailing bytes");
    let count_offset = duo(&[]).len() - 4;
    for (n, error) in [
        (0, "trailing bytes"),
        (1, "trailing bytes"),
        (3, "truncated image"),
        (65536, "too many rows"),
    ] {
        let mut wrong = valid.clone();
        wrong[count_offset..count_offset + 4].copy_from_slice(&u32le(n));
        reject(&wrong, error);
    }
}

#[test]
fn metadata_cannot_create_a_root_or_override_the_target() {
    let row = attrs(0, 1);
    for ns in [vec![high(0)], vec![link(3, 0), high(0)]] {
        let base = pack(
            &[named_key("x", 0), named_key("y", 0)],
            &ns,
            &[own_row(1, link(0, 0))],
        );
        reject(
            &attach(base, std::slice::from_ref(&row)),
            "unattached metadata owner",
        );
    }
    let system = [text(b"System`"), text(b"Default"), vec![0; 9]].concat();
    reject(
        &attach(pack(&[system], &[high(0)], &[]), std::slice::from_ref(&row)),
        "System metadata override",
    );
    let bytes = single(row);
    let mut protected = Session::new();
    protected.set_attribute_set_for_symbol(
        named("x"),
        AttributeSet::from_attribute(Attribute::Protected),
    );
    assert_eq!(
        import(&bytes, protected).err(),
        Some("protected metadata override")
    );
    let mut baseline = Session::new();
    baseline
        .syntax_information
        .insert(named("x"), Expr::string("existing"));
    assert_eq!(
        import(&bytes, baseline).err(),
        Some("target metadata collision")
    );
}

#[test]
fn collisions_are_per_owner_and_unrelated_baseline_counts_are_rebuilt() {
    use crate::runtime::test_builtins::session_with_test_control_builtins as session;
    let bytes = single(entry(
        0,
        2,
        &[],
        None,
        &[message(b"dual", [1, 1], &[zero(), zero()])],
    ));
    for form in [
        "SetAttributes[x, Temporary]",
        "Options[x] = {key -> 1}",
        r#"SyntaxInformation[x] = {"ArgumentsPattern" -> {_}}"#,
        r#"x::unrelated = "existing""#,
    ] {
        let mut stage = session();
        eval(&mut stage, form);
        assert!(!stage.definitions.contains_key(&named("x")));
        assert_eq!(
            import(&bytes, stage).err(),
            Some("target metadata collision"),
            "{form}"
        );
    }
    let mut stage = session();
    eval(
        &mut stage,
        r#"local::one = "target"; local::two := delayed"#,
    );
    stage.message_symbol_counts.clear();
    stage.message_symbol_counts.insert(named("phantom"), 33);
    stage.resource_limits.eval_memory_limit = Some(usize::MAX);
    stage.begin_top_level_interrupt_budget();
    let s = import(&bytes, stage).unwrap();
    assert_eq!(s.message_symbol_counts.len(), 2);
    assert_eq!(s.message_symbol_counts[&named("local")], 2);
    assert_eq!(s.message_symbol_counts[&named("x")], 1);
    assert_eq!(
        s.checkpoint_memory_proxy_bytes(),
        Some(s.current_memory_proxy_bytes_for_test())
    );
    assert_eq!(encode(&s).unwrap(), bytes);
}
