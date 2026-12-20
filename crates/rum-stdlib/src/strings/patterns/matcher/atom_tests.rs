use super::split_trim::trim_string_patterns;
use super::*;
use std::cell::Cell;

thread_local! {
    static PROBES: Cell<usize> = const { Cell::new(0) };
    static ENUMERATIONS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn note_probe() {
    PROBES.set(PROBES.get() + 1);
}

pub(super) fn note_enumeration() {
    ENUMERATIONS.set(ENUMERATIONS.get() + 1);
}

fn reset_counts() {
    PROBES.set(0);
    ENUMERATIONS.set(0);
}

fn counts() -> (usize, usize) {
    (PROBES.get(), ENUMERATIONS.get())
}

fn session() -> Session {
    let mut session = Session::new();
    crate::install_core(&mut session);
    session
}

#[test]
fn trim_and_repeat_bound_boundary_work_without_enumerating_endpoints() {
    let mut session = session();
    for (pattern, n) in [("DigitCharacter", 2048), ("Shortest[NumberString]", 256)] {
        let source = format!(r#"StringTrim[StringJoin["x", StringRepeat["1", {n}]], {pattern}]"#);
        reset_counts();
        assert_eq!(
            session.eval_request(&source).unwrap().value,
            Expr::string("x")
        );
        // Each suffix digit and two failed probes of the remaining x.
        assert_eq!(counts(), (n + 2, 0), "{source}");
    }
    for pattern in ["DigitCharacter", "NumberString"] {
        let source = format!(r#"StringMatchQ[StringRepeat["1", 128], Repeated[{pattern}]]"#);
        reset_counts();
        assert_eq!(
            session.eval_request(&source).unwrap().value,
            bool_expr(true)
        );
        assert_eq!(counts(), (128, 0), "{source}");
    }

    // A one-part sequence forces the general matcher with the same language.
    // For x1111, prefix failure then suffix scans of lengths 5, 4, 3, 2, 1.
    let atom = StringPattern::Sequence(vec![StringPattern::NumberString]);
    let trim = StringPattern::Shortest(Box::new(atom.clone()));
    reset_counts();
    assert_eq!(
        trim_string_patterns(&['x', '1', '1', '1', '1'], &[trim]),
        "x"
    );
    assert_eq!(counts(), (0, 16));
    // For 1111, the successive frontiers have 1, 4, 3, 2, 1 states.
    reset_counts();
    assert!(string_match_q(
        &['1'; 4],
        &[repeated(atom)],
        Default::default()
    ));
    assert_eq!(counts(), (0, 11));
}

fn repeated(pattern: StringPattern) -> StringPattern {
    StringPattern::Repeated {
        pattern: Box::new(pattern),
        min: 1,
        max: None,
    }
}

#[test]
fn numeric_scans_agree_with_the_general_matcher_on_short_inputs() {
    let atom = StringPattern::NumberString;
    let wrapped = StringPattern::Sequence(vec![atom.clone()]);
    let trim = [StringPattern::Shortest(Box::new(atom.clone()))];
    let general_trim = [StringPattern::Shortest(Box::new(wrapped.clone()))];
    let repeat = [repeated(atom)];
    let general_repeat = [repeated(wrapped)];
    let alphabet = ['1', '+', '-', '.', 'x'];
    for len in 0..=5 {
        for mut code in 0..alphabet.len().pow(len) {
            let chars = (0..len)
                .map(|_| {
                    let ch = alphabet[code % alphabet.len()];
                    code /= alphabet.len();
                    ch
                })
                .collect::<Vec<_>>();
            assert_eq!(
                trim_string_patterns(&chars, &trim),
                trim_string_patterns(&chars, &general_trim),
                "trim {chars:?}"
            );
            assert_eq!(
                string_match_q(&chars, &repeat, Default::default()),
                string_match_q(&chars, &general_repeat, Default::default()),
                "repeat {chars:?}"
            );
        }
    }
}

#[test]
fn trim_preserves_scalar_classes_signs_and_shortest_suffix_selection() {
    let mut session = session();
    for (source, expected) in [
        (r#"StringTrim["12٣猫４5", DigitCharacter]"#, "٣猫４"),
        (r#"StringTrim["猫🙂β", LetterCharacter]"#, "🙂"),
        (r#"StringTrim["λ2_🙂é", WordCharacter]"#, "🙂"),
        (r#"StringTrim["!。x!", PunctuationCharacter]"#, "。x"),
        (r#"StringTrim[" a\t", WhitespaceCharacter]"#, "a"),
        (r#"StringTrim["猫🙂", _]"#, ""),
        (r#"StringTrim["", Shortest[NumberString]]"#, ""),
        (
            r#"StringTrim["-12+.3猫+.45-67", Shortest[NumberString]]"#,
            "猫",
        ),
        (r#"StringTrim["1.α2.", Shortest[NumberString]]"#, ".α2."),
        (r#"StringTrim["x--.5", Shortest[NumberString]]"#, "x-"),
    ] {
        assert_eq!(
            session.eval_request(source).unwrap().value,
            Expr::string(expected),
            "{source}"
        );
    }
}

#[test]
fn repeated_numbers_allow_decimal_splits_and_respect_empty_minimum() {
    let mut session = session();
    for (value, matched) in [
        ("", false),
        ("+.5-12.30", true),
        ("1.2.", true),
        ("1..2", true),
        (".1.", false),
        ("1+", false),
        ("1٣", false),
        ("1e3", false),
    ] {
        let source =
            format!(r#"StringMatchQ["{value}", Repeated[NumberString], IgnoreCase -> True]"#);
        assert_eq!(
            session.eval_request(&source).unwrap().value,
            bool_expr(matched),
            "{source}"
        );
    }
    for source in [
        r#"StringMatchQ["", RepeatedNull[NumberString]]"#,
        r#"StringMatchQ["", RepeatedNull[DigitCharacter]]"#,
        r#"StringMatchQ["é猫", Repeated[LetterCharacter]]"#,
    ] {
        assert_eq!(
            session.eval_request(source).unwrap().value,
            bool_expr(true),
            "{source}"
        );
    }
}

#[test]
fn pattern_choices_bindings_anchors_and_bounds_use_general_matcher() {
    let mut session = session();
    for (source, expected) in [
        (
            r#"StringTrim["1.α2.", Longest[NumberString]]"#,
            Expr::string("α"),
        ),
        (
            r#"StringTrim["1x2", {Shortest[NumberString], "1x"}]"#,
            Expr::string(""),
        ),
        (
            r#"StringTrim["123x12", StartOfString ~~ DigitCharacter]"#,
            Expr::string("23x12"),
        ),
        (
            r#"StringTrim["12x34", DigitCharacter ~~ EndOfString]"#,
            Expr::string("12x"),
        ),
        (
            r#"StringTrim["12x33", Pattern[p, DigitCharacter] ~~ Pattern[p, DigitCharacter]]"#,
            Expr::string("12x"),
        ),
        (
            r#"StringMatchQ["1+2", Repeated[Pattern[p, NumberString]]]"#,
            bool_expr(false),
        ),
        (
            r#"StringMatchQ["1+2", Repeated[NumberString, {1}]]"#,
            bool_expr(false),
        ),
        (
            r#"StringMatchQ["1", Repeated[NumberString, {2, Infinity}]]"#,
            bool_expr(false),
        ),
        (
            r#"StringMatchQ["1+2", Repeated[Shortest[NumberString]]]"#,
            bool_expr(true),
        ),
        (
            r#"StringMatchQ["12", Repeated[DigitCharacter ~~ EndOfString]]"#,
            bool_expr(false),
        ),
        (
            r#"StringMatchQ["x", {Repeated[DigitCharacter], "x"}]"#,
            bool_expr(true),
        ),
    ] {
        reset_counts();
        assert_eq!(
            session.eval_request(source).unwrap().value,
            expected,
            "{source}"
        );
        assert_eq!(PROBES.get(), 0, "{source}");
        assert!(ENUMERATIONS.get() > 0, "{source}");
    }
}
