use super::*;
use crate::runtime::test_builtins::session_with_test_rewrite_builtins;
use crate::runtime::vm::reconstruct::probe::exact::observe;
use std::cell::Cell;

thread_local! {
    pub(super) static NORMALIZATIONS: Cell<usize> = const { Cell::new(0) };
}

#[test]
fn scalar_matchq_borrows_plain_blanks_and_rechecks_live_attributes() {
    let mut s = session_with_test_rewrite_builtins();
    let blank = Symbol::system("Blank");
    let initial = s.attribute_set_for_symbol(&blank);
    for (attrs, normalized) in [
        (initial, 0),
        (initial.with(Attribute::Flat), 1),
        (initial.with(Attribute::Orderless), 1),
        (initial, 0),
    ] {
        s.set_attribute_set_for_symbol(blank, attrs);
        for (source, expected) in [
            ("MatchQ[1,_Integer]", "True"),
            (r#"MatchQ["x",_Integer]"#, "False"),
            ("MatchQ[1,HoldPattern[_]]", "True"),
            ("MatchQ[1,Blank[7]]", "False"),
        ] {
            NORMALIZATIONS.take();
            let (value, log) = observe(None, None, || s.eval_request(source).unwrap().value);
            assert_eq!(value, system_expr(expected), "{source}");
            assert!(log.raw.is_empty(), "unexpected reconstruction for {source}");
            assert_eq!(NORMALIZATIONS.take(), normalized, "{source} {attrs:?}");
        }
    }

    let _debugger = s.vm_pause_handle().unwrap();
    let (value, log) = observe(None, None, || {
        s.eval_request("MatchQ[1,_Integer]").unwrap().value
    });
    assert_eq!(value, system_expr("True"));
    assert_eq!(log.raw, [false], "observed calls must still reconstruct");
}

#[test]
fn scalar_matchq_declines_nonblank_heads_and_nonatomic_constraints() {
    let s = session_with_test_rewrite_builtins();
    for source in [
        "Global`Blank[Integer]",
        "BlankSequence[Integer]",
        "Blank[Integer, Integer]",
        "HoldPattern[Blank[f[1]]]",
    ] {
        let pattern = s.lower_text(source).unwrap();
        assert_eq!(
            s.fast_match_q_blank_value(&[Expr::small_integer(1), pattern]),
            None,
            "{source}"
        );
    }
}
