//! Independent wire fixtures. None of the builders call the product writer.
//! Each negative test invokes the private reader with an otherwise valid frame.

use super::*;

mod attached;
mod bounded;
mod caps;
mod hostile;
mod links;
mod numbers;
mod rebuild;
mod units;

type Bytes = Vec<u8>;

fn u32le(value: usize) -> Bytes {
    u32::try_from(value).unwrap().to_le_bytes().to_vec()
}

fn text(value: &[u8]) -> Bytes {
    [u32le(value.len()), value.to_vec()].concat()
}

fn table(rows: &[Bytes]) -> Bytes {
    let payload = rows.concat();
    [u32le(payload.len()), u32le(rows.len()), payload].concat()
}

fn fixed_total(bytes: &mut [u8]) {
    let len = u32le(bytes.len());
    bytes[12..16].copy_from_slice(&len);
}

fn pack(symbols: &[Bytes], namespace: &[Bytes], definitions: &[Bytes]) -> Bytes {
    let mut bytes = [
        b"\xffRUMSNAP\x01\0\0\0\0\0\0\0".to_vec(),
        table(symbols),
        table(namespace),
        table(&[]),
        table(definitions),
        table(&[]),
    ]
    .concat();
    fixed_total(&mut bytes);
    bytes
}

fn named_key(name: &str, generation: u64) -> Bytes {
    [
        text(b"Global`"),
        text(name.as_bytes()),
        vec![0],
        generation.to_le_bytes().to_vec(),
    ]
    .concat()
}

fn high(n: u64) -> Bytes {
    [vec![5], n.to_le_bytes().to_vec()].concat()
}

fn link(tag: u8, index: usize) -> Bytes {
    [vec![tag], u32le(index)].concat()
}

fn own_row(index: usize, value: Bytes) -> Bytes {
    [u32le(index), vec![0, 0], value, u32le(0)].concat()
}

fn simple(value: Bytes) -> Bytes {
    pack(&[named_key("x", 0)], &[high(0)], &[own_row(0, value)])
}

fn zero() -> Bytes {
    vec![2, 0, 0, 0, 0, 0]
}

fn reject(bytes: &[u8], expected: &str) {
    match import(bytes, Session::new()) {
        Ok(_) => panic!("accepted invalid image, wanted {expected}"),
        Err(actual) => assert_eq!(actual, expected),
    }
}

#[test]
fn golden_frames_cover_empty_state_and_minimal_zero() {
    let empty = pack(&[], &[high(0)], &[]);
    assert_eq!(empty.len(), 65);
    assert_eq!(encode(&Session::new()).unwrap(), empty);
    let x = simple(zero());
    assert_eq!(x.len(), 106);
    assert_eq!(image("x=0"), x);
    let s = import(&x, Session::new()).unwrap();
    assert_eq!(own(&s, "x"), Expr::small_integer(0));
    assert_eq!(encode(&s).unwrap(), x);
}

#[test]
fn all_truncations_and_old_text_are_rejected_without_replacing_a_target() {
    let original = image("f[x_] := HoldComplete[x, \"abc\"] /; probe[x]");
    let mut target = Session::new();
    eval(&mut target, "keep = 11");
    let before = encode(&target).unwrap();
    let mut try_restore = |input: &[u8]| {
        if let Ok(restored) = import(input, Session::new()) {
            target = restored;
        }
        assert_eq!(
            encode(&target).unwrap(),
            before,
            "unexpected swap at {} bytes",
            input.len()
        );
        assert_eq!(own(&target, "keep"), Expr::small_integer(11));
    };
    for end in 0..original.len() {
        try_restore(&original[..end]);
        if end >= 16 {
            let mut bytes = original[..end].to_vec();
            fixed_total(&mut bytes);
            try_restore(&bytes);
        }
    }
    for text in [b"".as_slice(), b"x = 9", b"Set[keep,3]\n"] {
        try_restore(text);
    }
    let mut extra = original;
    extra.push(0);
    try_restore(&extra);
    fixed_total(&mut extra);
    try_restore(&extra);
}

#[test]
fn header_section_lengths_counts_overflow_and_unsupported_sections() {
    let bytes = simple(zero());
    for (offset, expected) in [
        (0, "wrong snapshot magic"),
        (7, "wrong snapshot magic"),
        (8, "unknown snapshot version"),
        (9, "unknown snapshot version"),
        (10, "unknown snapshot flags"),
        (11, "unknown snapshot flags"),
        (12, "invalid total length"),
    ] {
        let mut edited = bytes.clone();
        edited[offset] ^= 0x80;
        reject(&edited, expected);
    }
    for (offset, word, expected) in [
        (16, u32::MAX, "truncated image"),
        (20, u32::MAX, "too many rows"),
        (20, 65_536, "too many rows"),
        (20, 0, "trailing bytes"),
        (20, 2, "truncated image"),
        (24, u32::MAX, "string too long"),
        (53, 0, "trailing bytes"),
        (70, 1, "unsupported snapshot section"),
        (102, 1, "truncated image"),
    ] {
        let mut edited = bytes.clone();
        edited[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        reject(&edited, expected);
    }
    let mut extra = bytes;
    extra.push(0);
    fixed_total(&mut extra);
    reject(&extra, "trailing bytes");
    extra[98] = 1;
    reject(&extra, "trailing bytes"); // nonempty metadata with a zero count
}

#[test]
fn definition_tag_delay_and_guard_counts_are_checked() {
    let bytes = simple(zero());
    for (offset, value, expected) in [
        (82, 1, "invalid symbol link"),
        (86, 4, "invalid definition kind"),
        (87, 2, "invalid boolean"),
        (88, 9, "unknown value tag"),
        (89, 2, "invalid boolean"),
        (97, 255, "truncated image"),
    ] {
        let mut edited = bytes.clone();
        edited[offset] = value;
        reject(&edited, expected);
    }
}

#[test]
fn every_accepted_one_byte_mutation_is_itself_canonical() {
    let good = image("f[x_] := HoldComplete[x, 0, 1, \"ok\"] /; True");
    let mut successes = 0;
    let mut failures = 0;
    for i in 0..good.len() {
        for bit in [1, 128] {
            let mut mutation = good.clone();
            mutation[i] ^= bit;
            match import(&mutation, Session::new()) {
                Err(_) => failures += 1,
                Ok(s) => {
                    successes += 1;
                    assert_eq!(
                        encode(&s).unwrap(),
                        mutation,
                        "noncanonical byte {i}, xor {bit}"
                    );
                }
            }
        }
    }
    assert!(successes > 0 && failures > 0);
}
