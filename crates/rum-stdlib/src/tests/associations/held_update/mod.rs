//! Observe the result and the owner independently. A positional read can be
//! right even when its write replaces a Rule with a bare value.
mod bulk;
mod callbacks;
mod diagnostics;
mod resume;

use super::{Session, core_session};

fn check(
    s: &mut Session,
    source: &str,
    expected: &str,
    messages: &[(&str, &str)],
    prints: &[&str],
) {
    let out = s.eval_text(source).unwrap();
    assert_eq!(out.prints, prints, "{source}");
    let actual = out
        .messages
        .iter()
        .map(|m| (m.symbol.as_str(), m.tag.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(actual, messages, "{source}");
    assert_eq!(out.value.to_string(), expected, "{source}");
}

fn clean(s: &mut Session, source: &str, value: &str) {
    check(s, source, value, &[], &[]);
}

const FIRST: &str = r#"a=<|"k"->1|>;a[[1]]+=9"#;

#[test]
fn positional_result_alone() {
    clean(&mut core_session(), FIRST, "10");
}

#[test]
fn positional_owner_retains_key() {
    let mut s = core_session();
    s.eval_text(FIRST).unwrap();
    clean(&mut s, "a", r#"Association[Rule["k", 10]]"#);
}

#[test]
fn postfix_returns_selection_before_increment() {
    clean(&mut core_session(), "a=<|x->1,y->5|>;a[[-1]]++", "5");
}

// Each row fixes the scalar result and stored value, the binary operand
// returned on refusal, and (result, first value, second value) for {6,12}.
struct Case {
    forms: &'static [&'static str],
    old: &'static str,
    result: &'static str,
    new: &'static str,
    rhs: &'static str,
    group: (&'static str, &'static str, &'static str),
}

const CASES: &[Case] = &[
    Case {
        forms: &["AddTo[@,3]", "AddTo[3][@]", "@+=3"],
        old: "12",
        result: "15",
        new: "15",
        rhs: "3",
        group: ("List[9, 15]", "9", "15"),
    },
    Case {
        forms: &["SubtractFrom[@,3]", "SubtractFrom[3][@]", "@-=3"],
        old: "12",
        result: "9",
        new: "9",
        rhs: "3",
        group: ("List[3, 9]", "3", "9"),
    },
    Case {
        forms: &["TimesBy[@,3]", "TimesBy[3][@]", "@*=3"],
        old: "12",
        result: "36",
        new: "36",
        rhs: "3",
        group: ("List[18, 36]", "18", "36"),
    },
    Case {
        forms: &["DivideBy[@,3]", "DivideBy[3][@]", "@/=3"],
        old: "12",
        result: "4",
        new: "4",
        rhs: "3",
        group: ("List[2, 4]", "2", "4"),
    },
    Case {
        forms: &["ApplyTo[@,f]", "ApplyTo[f][@]", "@//=f"],
        old: "12",
        result: "f[12]",
        new: "f[12]",
        rhs: "f",
        group: ("f[List[6, 12]]", "f[List[6, 12]]", "f[List[6, 12]]"),
    },
    Case {
        forms: &["AppendTo[@,3]", "AppendTo[3][@]"],
        old: "{1,2}",
        result: "List[1, 2, 3]",
        new: "List[1, 2, 3]",
        rhs: "3",
        group: ("List[6, 12, 3]", "List[6, 12, 3]", "List[6, 12, 3]"),
    },
    Case {
        forms: &["PrependTo[@,3]", "PrependTo[3][@]"],
        old: "{1,2}",
        result: "List[3, 1, 2]",
        new: "List[3, 1, 2]",
        rhs: "3",
        group: ("List[3, 6, 12]", "List[3, 6, 12]", "List[3, 6, 12]"),
    },
    Case {
        forms: &["Increment[@]", "@++"],
        old: "12",
        result: "12",
        new: "13",
        rhs: "",
        group: ("List[6, 12]", "7", "13"),
    },
    Case {
        forms: &["Decrement[@]", "@--"],
        old: "12",
        result: "12",
        new: "11",
        rhs: "",
        group: ("List[6, 12]", "5", "11"),
    },
    Case {
        forms: &["PreIncrement[@]", "++@"],
        old: "12",
        result: "13",
        new: "13",
        rhs: "",
        group: ("List[7, 13]", "7", "13"),
    },
    Case {
        forms: &["PreDecrement[@]", "--@"],
        old: "12",
        result: "11",
        new: "11",
        rhs: "",
        group: ("List[5, 11]", "5", "11"),
    },
];

fn spellings() -> impl Iterator<Item = (&'static str, &'static Case)> {
    CASES
        .iter()
        .flat_map(|case| case.forms.iter().map(move |&form| (form, case)))
}

#[test]
fn every_spelling_selects_values_and_preserves_siblings() {
    let mut s = core_session();
    for (form, case) in spellings() {
        let Case {
            old, result, new, ..
        } = *case;
        for sel in ["2", "-2", r#""k""#, r#"Key["k"]"#] {
            let call = form.replace('@', &format!("a[[{sel}]]"));
            clean(
                &mut s,
                &format!(r#"a=<|j->0,"k"->{old},z:>Print[9]|>;{{{call},a}}"#),
                &format!(
                    r#"List[{result}, Association[Rule[j, 0], Rule["k", {new}], RuleDelayed[z, Print[9]]]]"#
                ),
            );
            let call = form.replace('@', &format!("b[[1,{sel},1,-1]]"));
            clean(
                &mut s,
                &format!(r#"b={{<|j->0,"k"->{{<|t->{old}|>}},z->5|>}};{{{call},b}}"#),
                &format!(
                    r#"List[{result}, List[Association[Rule[j, 0], Rule["k", List[Association[Rule[t, {new}]]]], Rule[z, 5]]]]"#
                ),
            );
        }
    }
}

#[test]
fn canonical_order_integer_keys_and_aliases_survive_named_writes() {
    let mut s = core_session();
    clean(
        &mut s,
        r#"a=<|2->0,1->4,2->5|>;b=a;{a[[1]]++,a[[System`Key[1]]]*=2,++Part["a",-2],a,b}"#,
        "List[5, 8, 7, Association[Rule[2, 7], Rule[1, 8]], Association[Rule[2, 5], Rule[1, 4]]]",
    );
    clean(
        &mut s,
        "a=<|f[1]->2,0->3|>;{a[[Key[f[1]]]]+=1,a[[Key[0]]]--,a}",
        "List[3, 3, Association[Rule[f[1], 3], Rule[0, 2]]]",
    );
}

#[test]
fn lists_keep_negative_positions_grouping_and_head_updates() {
    for (source, result) in [
        ("a={1,2};{a[[-1]]+=3,a}", "List[5, List[1, 5]]"),
        (
            "a={{1,2},{3,4}};{a[[All,2]]++,a}",
            "List[List[2, 4], List[List[1, 3], List[3, 5]]]",
        ),
        (
            "a={{1},{2}};{AppendTo[a[[-1]],3],a}",
            "List[List[2, 3], List[List[1], List[2, 3]]]",
        ),
        ("a={1,2};{a[[0]]//=f,a}", "List[f[List], f[List][1, 2]]"),
    ] {
        clean(&mut core_session(), source, result);
    }
}
