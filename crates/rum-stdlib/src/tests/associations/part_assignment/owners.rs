use super::*;

#[test]
fn the_last_selector_can_rebind_the_root() {
    let mut s = core_session();
    clean(&mut s, "a=<|k->{1,2}|>;a[[1,(a=<|j->{4,5}|>;2)]]=9", "9");
    clean(&mut s, "a", "Association[Rule[j, List[4, 9]]]");
}

#[test]
fn supported_symbol_rebindings_can_cross_container_kinds() {
    for (source, value) in [
        ("a={1};a[[(a=<|j->2|>;1)]]=9;a", "Association[Rule[j, 9]]"),
        ("a=<|k->1|>;a[[(a={2};1)]]=9;a", "List[9]"),
        ("a={1};a[[1]]=(a=<|j->2|>;9);a", "Association[Rule[j, 9]]"),
        ("a=<|k->1|>;a[[1]]=(a={2};9);a", "List[9]"),
        (
            "a=<|k->1|>;a[[Key[(a=<|j->2|>;k)]]]=9;a",
            "Association[Rule[j, 2], Rule[k, 9]]",
        ),
        (
            r#"a=<|k->1|>; Part["a",-1]=9; a"#,
            "Association[Rule[k, 9]]",
        ),
        (
            r#"a=<|k->1|>; Part["a",(a=<|j->2|>;"x")]=9; a"#,
            r#"Association[Rule[j, 2], Rule["x", 9]]"#,
        ),
    ] {
        clean(&mut core_session(), source, value);
    }
}

#[test]
fn string_owners_remain_association_only() {
    let mut s = core_session();
    check(
        &mut s,
        r#"a=<|k->1|>;Part["a",(a={2};1)]=9"#,
        "9",
        &[(
            "Set",
            "argform",
            "expected Part assignment owner a to have a current Association value",
        )],
        &[],
    );
    clean(&mut s, "a", "List[2]");
    check(
        &mut s,
        r#"Part["a",(Print[1];1)]=9"#,
        "9",
        &[(
            "Set",
            "argform",
            r#"expected Part assignment owner to be a symbol, got "a""#,
        )],
        &[],
    );
}

#[test]
fn lost_authority_is_reported_before_the_path_is_interpreted() {
    let invalid = "expected Part assignment owner a to have a current List or Association value";
    for (selector, tag, text) in [
        ("(a=42;0)", "argform", invalid),
        ("(a=Association[bad];1)", "argform", invalid),
        ("(a:=Print[9];1)", "argform", invalid),
        ("Key[(Clear[a];k)]", "argform", invalid),
        ("(Protect[a];0)", "wrsym", "Symbol a is Protected."),
        ("Key[(Protect[a];k)]", "wrsym", "Symbol a is Protected."),
        (
            "(Remove[a];0)",
            "argform",
            "Part assignment owner a has been removed",
        ),
        (
            "Key[(Remove[a];k)]",
            "argform",
            "Part assignment owner a has been removed",
        ),
    ] {
        check(
            &mut core_session(),
            &format!("a=<|k->1|>;a[[{selector}]]=9"),
            "9",
            &[("Set", tag, text)],
            &[],
        );
    }
    for setup in ["a:={1}", "a={1};Clear[a]"] {
        check(
            &mut core_session(),
            &format!("{setup};a[[0]]=9"),
            "9",
            &[(
                "Set",
                "argform",
                "expected Part assignment owner a to have a current List value",
            )],
            &[],
        );
    }
}

#[test]
fn protection_timing_is_route_specific() {
    for (setup, prints) in [
        ("a=<|k->1|>", &["rhs"][..]),
        ("a={1}", &["rhs", "selector"][..]),
    ] {
        check(
            &mut core_session(),
            &format!(r#"{setup}; Protect[a]; a[[(Print["selector"];1)]]=(Print["rhs"];9)"#),
            "9",
            &[("Set", "wrsym", "Symbol a is Protected.")],
            prints,
        );
    }
}

#[test]
fn callbacks_are_prepared_once_in_order() {
    let mut s = core_session();
    check(
        &mut s,
        r#"a=<|k->{1}|>;a[[(Print["one"];1),(Print["two"];1)]]=(Print["rhs"];5)"#,
        "5",
        &[],
        &["rhs", "one", "two"],
    );
    clean(&mut s, "a", "Association[Rule[k, List[5]]]");
    check(
        &mut s,
        r#"a[[(Print["first"];0),(Print["next"];1)]]=9"#,
        "9",
        &[(
            "Set",
            "argform",
            "expected a nonzero machine-sized integer, string or Key[expr] Part selector for an Association, got 0",
        )],
        &["first", "next"],
    );
}

#[test]
fn throw_stops_preparation_without_undoing_callback_writes() {
    let mut s = core_session();
    clean(&mut s, "a=<|k->1|>;Catch[a[[(Print[1];1)]]=Throw[7]]", "7");
    clean(&mut s, "Catch[a[[Throw[8],(Print[2];1)]]=9]", "8");
    clean(&mut s, "a", "Association[Rule[k, 1]]");
    clean(&mut s, "Catch[a[[(a=<|j->2|>;1),Throw[3]]]=9]", "3");
    clean(&mut s, "a", "Association[Rule[j, 2]]");
}
