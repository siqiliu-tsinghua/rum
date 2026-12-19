use super::*;
use rum_runtime::SessionRequestError;
use std::cell::Cell;

// Observe the actual expensive operations, not just eligibility predicates.
thread_local! {
    static RHS_SPLITS: Cell<usize> = const { Cell::new(0) };
    static STATE_SEARCHES: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn note_rhs_split() {
    RHS_SPLITS.set(RHS_SPLITS.get() + 1);
}

pub(super) fn note_state_search() {
    STATE_SEARCHES.set(STATE_SEARCHES.get() + 1);
}

fn session() -> Session {
    let mut s = Session::new();
    crate::install_core(&mut s);
    s
}

#[test]
fn guarded_replace_materializes_each_rhs_once_after_options() {
    let mut s = session();
    RHS_SPLITS.set(0);
    let wait = s
        .eval_request(
            r#"StringReplace["aba", {"a" :> ("bad" /; False), "a" -> "Y"},
                IgnoreCase :> (InputString["option"]; False)]"#,
        )
        .unwrap_err();
    assert!(
        matches!(wait.error, SessionRequestError::InputRequired { request } if request.prompt == "option")
    );
    assert_eq!(RHS_SPLITS.get(), 0, "discarded rules before option read");
    let done = s.resume_eval_request_with_input("").unwrap();
    assert_eq!(done.value, Expr::string("YbY"));
    assert_eq!(RHS_SPLITS.get(), 2);
}

#[test]
fn guarded_replace_invalid_rules_still_block_delayed_options() {
    let mut s = session();
    for rules in [
        "{}",
        r#""" -> "bad""#,
        r#"{{"a" -> "bad"}}"#,
        r#"Global`Rule["a", "bad"]"#,
        r#"RuleDelayed["a"]"#,
        r#"{"a" :> ("x" /; True), StringExpression["a", unknown] -> "bad"}"#,
    ] {
        let source =
            format!(r#"StringReplace["a", {rules}, IgnoreCase :> InputString["unexpected"]]"#);
        let done = s.eval_request(&source).unwrap();
        assert_eq!(done.value, s.lower_text(&source).unwrap(), "{source}");
    }
}

#[test]
fn guarded_replace_exact_literals_avoid_state_search_even_in_lookahead() {
    let mut s = session();
    for (source, expected) in [
        (
            r#"StringReplace["--猫x猫x", "猫x" :> ("Q" /; True)]"#,
            "--QQ",
        ),
        (
            r#"StringReplace["猫y猫x猫", "猫x" :> ("Q" /; True)]"#,
            "猫yQ猫",
        ),
        (
            r#"StringReplace["--猫x猫y", {"猫x" :> ("bad" /; False), "猫" -> "Y"}]"#,
            "--YxYy",
        ),
    ] {
        STATE_SEARCHES.set(0);
        assert_eq!(
            s.eval_request(source).unwrap().value,
            Expr::string(expected)
        );
        assert_eq!(STATE_SEARCHES.get(), 0, "{source}");
    }
}

#[test]
fn guarded_replace_case_folding_captures_and_anchors_keep_state_search() {
    let mut s = session();
    for (source, expected) in [
        (
            r#"StringReplace["--AA", "aa" :> ("X" /; True), IgnoreCase -> True]"#,
            "--X",
        ),
        (
            r#"StringReplace["--xy", {"xy" :> ("bad" /; False),
                Pattern[p, "x?"] :> StringJoin["<", p, ">"], EndOfString -> "!"}]"#,
            "--<xy>!",
        ),
    ] {
        STATE_SEARCHES.set(0);
        assert_eq!(
            s.eval_request(source).unwrap().value,
            Expr::string(expected)
        );
        assert!(STATE_SEARCHES.get() > 0, "{source}");
    }
}
