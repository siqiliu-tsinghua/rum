use super::*;
use crate::runtime::SymbolDefinition;

fn int(negative: u8, magnitude: &[u8]) -> Bytes {
    [vec![negative], text(magnitude)].concat()
}

fn number(n: Bytes) -> Bytes {
    [vec![2], n].concat()
}

fn ratio(n: Bytes, d: Bytes) -> Bytes {
    [vec![3], n, d].concat()
}

#[test]
fn value_tags_and_minimal_little_endian_magnitudes_round_trip() {
    let mut source = Session::new();
    let big = (BigInt::from(1) << 128usize) + BigInt::from(255);
    let rational = Rational::new((-257).into(), 3.into()).unwrap();
    let inner = Expr::call(Expr::Atom(Atom::Symbol(named("x"))), vec![]);
    let value = Expr::call(
        inner,
        vec![
            Expr::string("Δ\0"),
            Expr::small_integer(-256),
            Expr::integer(big),
            Expr::rational(rational),
            Expr::small_integer(0),
        ],
    );
    source
        .definitions
        .insert(named("x"), SymbolDefinition::with_own_value(value.clone()));
    let mut magnitude = vec![0; 17];
    magnitude[0] = 255;
    magnitude[16] = 1;
    let bytes = simple(
        [
            link(4, 5),
            link(4, 0),
            link(0, 0),
            vec![1],
            text("Δ\0".as_bytes()),
            number(int(1, &[0, 1])),
            number(int(0, &magnitude)),
            ratio(int(1, &[1, 1]), int(0, &[3])),
            zero(),
        ]
        .concat(),
    );
    assert_eq!(encode(&source).unwrap(), bytes);
    let restored = import(&bytes, Session::new()).unwrap();
    assert_eq!(own(&restored, "x"), value);
    assert_eq!(encode(&restored).unwrap(), bytes);
}

#[test]
fn reject_noncanonical_integer_rational_utf8_and_call_fields() {
    for (value, expected) in [
        (number(int(1, &[])), "non-minimal integer"),
        (number(int(0, &[0])), "non-minimal integer"),
        (number(int(1, &[4, 0])), "non-minimal integer"),
        (number(int(2, &[1])), "invalid boolean"),
        (number(int(0, &[1; 4097])), "integer too large"),
        (ratio(int(0, &[1]), int(0, &[])), "non-canonical rational"),
        (ratio(int(0, &[1]), int(1, &[2])), "non-canonical rational"),
        (ratio(int(0, &[1]), int(0, &[1])), "non-canonical rational"),
        (ratio(int(0, &[2]), int(0, &[4])), "non-canonical rational"),
        (ratio(int(0, &[]), int(0, &[5])), "non-canonical rational"),
        ([vec![1], text(&[0xc0, 0x80])].concat(), "invalid UTF-8"),
        (link(1, 65537), "string too long"),
        (link(0, 1), "invalid value symbol link"),
        (link(4, u32::MAX as usize), "too many call arguments"),
        ([link(4, 3), link(0, 0)].concat(), "truncated image"),
    ] {
        reject(&simple(value), expected);
    }
}

#[test]
fn depth_and_atom_caps_are_symmetric() {
    let nested = |depth: usize| simple([link(4, 0).repeat(depth - 1), zero()].concat());
    for bytes in [
        nested(128),
        simple(number(int(0, &[255; 4096]))),
        simple([vec![1], text(&[b'x'; 65536])].concat()),
    ] {
        let restored = import(&bytes, Session::new()).unwrap();
        assert_eq!(encode(&restored).unwrap(), bytes);
    }
    reject(&nested(129), "expression depth or node limit");
    let mut deep = Expr::small_integer(0);
    for _ in 0..128 {
        deep = Expr::call(deep, vec![]);
    }
    for (value, expected) in [
        (deep, "expression depth or node limit"),
        (Expr::string("a".repeat(65537)), "string too long"),
        (
            Expr::integer(BigInt::from(1) << 32768usize),
            "integer too large",
        ),
    ] {
        let mut s = Session::new();
        s.definitions
            .insert(named("x"), SymbolDefinition::with_own_value(value));
        assert_eq!(encode(&s), Err(expected));
    }
}
