//! Immediate Set[Part[...], rhs]. A successful return alone cannot prove a write.
mod diagnostics;
mod owners;

use super::{Session, core_session};

fn check(
    s: &mut Session,
    source: &str,
    value: &str,
    messages: &[(&str, &str, &str)],
    prints: &[&str],
) {
    let out = s.eval_text(source).unwrap();
    assert_eq!(out.value.to_string(), value, "{source}");
    let actual: Vec<_> = out
        .messages
        .iter()
        .map(|m| (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()))
        .collect();
    assert_eq!(actual, messages, "{source}");
    assert_eq!(out.prints, prints, "{source}");
}

fn clean(s: &mut Session, source: &str, value: &str) {
    check(s, source, value, &[], &[]);
}

const FIRST: &str = r#"a=<|"k"->0,"j"->1|>;a[[1]]=9"#;

#[test]
fn assignment_returns_the_immediate_rhs() {
    clean(&mut core_session(), FIRST, "9");
}

#[test]
fn assignment_changes_the_stored_owner() {
    let mut s = core_session();
    clean(&mut s, FIRST, "9");
    clean(&mut s, "a", r#"Association[Rule["k", 9], Rule["j", 1]]"#);
    clean(
        &mut s,
        r#"a=<|"k"->0,"j"->1|>;{a[[1]]=9,a}"#,
        r#"List[9, Association[Rule["k", 9], Rule["j", 1]]]"#,
    );
}

#[test]
fn negative_position_counts_from_the_back() {
    clean(
        &mut core_session(),
        r#"a=<|"k"->0,"j"->1|>;{a[[-1]]=9,a}"#,
        r#"List[9, Association[Rule["k", 0], Rule["j", 9]]]"#,
    );
}

#[test]
fn integer_key_is_independent_of_slot() {
    let mut s = core_session();
    clean(
        &mut s,
        "a=<|2->20,1->10|>;{a[[1]],a[[Key[1]]],a[[1]]=9,a}",
        "List[20, 10, 9, Association[Rule[2, 9], Rule[1, 10]]]",
    );
    clean(
        &mut s,
        "a=<|2->20,1->10|>;{a[[Key[1]]]=9,a}",
        "List[9, Association[Rule[2, 20], Rule[1, 9]]]",
    );
    clean(
        &mut s,
        "a[[Key[f[0]]]]=8; a[[Key[0]]]=7; a",
        "Association[Rule[2, 20], Rule[1, 9], Rule[f[0], 8], Rule[0, 7]]",
    );
}

#[test]
fn positional_replacement_keeps_the_rule() {
    clean(
        &mut core_session(),
        "a=<|k:>Print[7]|>; a[[1]]=4; a",
        "Association[Rule[k, 4]]",
    );
}

#[test]
fn canonical_slots_keep_key_order_and_sharing() {
    let mut s = core_session();
    clean(
        &mut s,
        "a=<|x->0,y->1,x->2|>;b=a;{a[[1]],a[[-1]],a[[-2]]=3}",
        "List[2, 1, 3]",
    );
    clean(
        &mut s,
        "{a,b}",
        "List[Association[Rule[x, 3], Rule[y, 1]], Association[Rule[x, 2], Rule[y, 1]]]",
    );
    clean(
        &mut s,
        "a[[2]]=a;a",
        "Association[Rule[x, 3], Rule[y, Association[Rule[x, 3], Rule[y, 1]]]]",
    );
}

#[test]
fn mixed_paths_change_only_the_selected_leaf() {
    let mut s = core_session();
    clean(
        &mut s,
        r#"a={{<|"k"->{<|p->4|>,2}|>}};b=a;a[[1,1,"k",1,-1]]=9"#,
        "9",
    );
    clean(
        &mut s,
        r#"a[[1,1,1,1,"new"]]=7; a[[1,1,1,2]]=6;{a,b}"#,
        r#"List[List[List[Association[Rule["k", List[Association[Rule[p, 9], Rule["new", 7]], 6]]]]], List[List[Association[Rule["k", List[Association[Rule[p, 4]], 2]]]]]]"#,
    );
    clean(
        &mut s,
        r#"a={<||>};a[[1,System`Key[1]]]=8;a"#,
        "List[Association[Rule[1, 8]]]",
    );
    clean(
        &mut s,
        r#"a=<|"k"->{0,0}|>; a[["k",2]]=8;a"#,
        r#"Association[Rule["k", List[0, 8]]]"#,
    );
}

#[test]
fn literal_delayed_association_can_be_rebuilt_without_forcing_siblings() {
    for path in [r#""k","j""#, "1,-1", r#"Key["k"],2"#] {
        let mut s = core_session();
        clean(
            &mut s,
            &format!(
                r#"a=<|"k":><|i:>Print[1],"j"->0,"j":>Print[2]|>,z:>Print[3]|>;a[[{path}]]=9"#
            ),
            "9",
        );
        clean(
            &mut s,
            "a",
            r#"Association[Rule["k", Association[RuleDelayed[i, Print[1]], Rule["j", 9]]], RuleDelayed[z, Print[3]]]"#,
        );
    }
    clean(
        &mut core_session(),
        "a=<|k:>{Print[0]}|>;a[[1]]=7;a",
        "Association[Rule[k, 7]]",
    );
}
