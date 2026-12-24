use super::*;

#[test]
fn rhs_selectors_current_and_update_run_once_in_order() {
    check(
        &mut core_session(),
        r#"a=<|k->0|>;b=a;
           f[v_]:=(Print["update"];v+4);
           {ApplyTo[a[[(Print["first"];a={1};1),
                       (Print["second"];a={<|j:>(Print["current"];7)|>};-1)]],
                    (Print["rhs"];a={9};f)],a,b}"#,
        "List[11, List[Association[Rule[j, 11]]], Association[Rule[k, 0]]]",
        &[],
        &["rhs", "first", "second", "current", "update"],
    );
}

#[test]
fn final_selector_alone_determines_the_current_owner() {
    let mut s = core_session();
    clean(
        &mut s,
        "a={1};{a[[(a=<|j->4|>;1)]]+=7,a}",
        "List[11, Association[Rule[j, 11]]]",
    );
    clean(
        &mut s,
        "a=<|j->4|>;{a[[(a={5};1)]]+=7,a}",
        "List[12, List[12]]",
    );
    clean(
        &mut s,
        "a=<|k->1|>;Protect[a];{a[[(Unprotect[a];1)]]+=2,a}",
        "List[3, Association[Rule[k, 3]]]",
    );
    clean(
        &mut s,
        "a=<|k->1|>;{a[[1]]//=(v|->(a=<|x->9|>;v+3)),a}",
        "List[4, Association[Rule[k, 4]]]",
    );
}

#[test]
fn selector_protection_stops_before_delayed_value() {
    check(
        &mut core_session(),
        "a=<|k:>Print[0]|>;{a[[(Print[2];Protect[a];1)]]+=(Print[1];7),a}",
        "List[7, Association[RuleDelayed[k, Print[0]]]]",
        &[("Set", "wrsym")],
        &["1", "2"],
    );
}

#[test]
fn removal_and_clearing_never_create_a_new_owner() {
    for (action, owner) in [("Remove[a]", r#"Removed["a"]"#), ("Clear[a]", "a")] {
        let mut s = core_session();
        check(
            &mut s,
            &format!(r#"a=<|"k"->1|>;{{a[[(Print[2];{action};"k")]]+=(Print[1];7),a}}"#),
            &format!("List[7, {owner}]"),
            &[("Set", "argform")],
            &["1", "2"],
        );
        clean(&mut s, "ValueQ[a]", "False");
    }
}

#[test]
fn update_cannot_write_through_new_protection_or_removal() {
    for (action, tag, value) in [
        ("Protect[a]", "wrsym", "Association[Rule[k, 1]]"),
        ("Remove[a]", "argform", r#"Removed["a"]"#),
    ] {
        check(
            &mut core_session(),
            &format!("a=<|k->1|>;f[v_]:=(Print[v];{action};v+2);{{a[[1]]//=f,a}}"),
            &format!("List[f, {value}]"),
            &[("Set", tag)],
            &["1"],
        );
    }
}

#[test]
fn touched_delayed_rules_become_immediate_without_forcing_siblings() {
    let mut s = core_session();
    for selector in ["1,-1", "Key[k],Key[j]"] {
        check(
            &mut s,
            &format!(
                "a=<|k:><|i:>Print[9],j->0,j:>(Print[1];4)|>,z:>Print[8]|>;{{a[[{selector}]]++,a}}"
            ),
            "List[4, Association[Rule[k, Association[RuleDelayed[i, Print[9]], Rule[j, 5]]], RuleDelayed[z, Print[8]]]]",
            &[],
            &["1"],
        );
    }
    check(
        &mut s,
        "a=<|k:>(Print[2];{1,2})|>;{AppendTo[a[[1]],3],a}",
        "List[List[1, 2, 3], Association[Rule[k, List[1, 2, 3]]]]",
        &[],
        &["2"],
    );
    check(
        &mut s,
        "a=<|k:>{Print[0]}|>;{a[[1,1]]+=9,a}",
        "List[9, Association[RuleDelayed[k, List[Print[0]]]]]",
        &[("Set", "argform")],
        &[],
    );
}

#[test]
fn vanished_positional_owner_has_no_container_to_classify() {
    for old in ["<|k->1|>", "{1}"] {
        for (action, owner) in [("Remove[a]", r#"Removed["a"]"#), ("Clear[a]", "a")] {
            check(
                &mut core_session(),
                &format!("a={old};{{a[[(Print[2];{action};1)]]+=(Print[1];7),a}}"),
                &format!("List[7, {owner}]"),
                &[("AddTo", "rvalue")],
                &["1", "2"],
            );
        }
    }
}

#[test]
fn selector_order_is_observable_independently_of_the_result() {
    check(
        &mut core_session(),
        r#"a=<|k->{4}|>;a[[(Print["one"];1),(Print["two"];1)]]+=(Print["rhs"];3)"#,
        "7",
        &[],
        &["rhs", "one", "two"],
    );
}

#[test]
fn throws_stop_at_the_originating_phase_and_keep_prior_effects() {
    for (call, result, prints) in [
        ("a[[Print[2]]] += (Print[1];Throw[5])", "5", &["1"][..]),
        (
            "a[[(Print[2];Throw[4]),Print[3]]] += (Print[1];7)",
            "4",
            &["1", "2"],
        ),
        ("a[[1]]//=(v|->(Print[v];Throw[3]))", "3", &["1"]),
    ] {
        check(
            &mut core_session(),
            &format!("a=<|k->1|>;{{Catch[{call}],a}}"),
            &format!("List[{result}, Association[Rule[k, 1]]]"),
            &[],
            prints,
        );
    }
}

#[test]
fn postfix_reads_a_delayed_value_once() {
    check(
        &mut core_session(),
        "a=<|k:>(Print[1];4)|>;a[[1]]++",
        "4",
        &[],
        &["1"],
    );
}

#[test]
fn a_key_cannot_write_a_container_replaced_by_a_selector() {
    for (binding, value) in [("1", "1"), ("{7}", "List[7]"), ("f[5]", "f[5]")] {
        check(
            &mut core_session(),
            &format!("a=<|k->1|>;{{a[[(a={binding};Key[k])]]+=9,a}}"),
            &format!("List[9, {value}]"),
            &[("Set", "argform")],
            &[],
        );
    }
}

#[test]
fn completed_rhs_moves_into_the_update_or_the_refusal() {
    for (body, value) in [
        ("a[[1]]+=First[{}]", "Plus[1, First[List[]]]"),
        ("a[[1]]*=Sequence[First[{}]]", "First[List[]]"),
        ("a[[1]]//=First[{}]", "First[List[]][1]"),
        ("f[v_]:=a[[1]]+=v;f[First[{}]]", "Plus[1, First[List[]]]"),
    ] {
        check(
            &mut core_session(),
            &format!("a=<|k->1|>;{body}"),
            value,
            &[("First", "nofirst")],
            &[],
        );
    }
    for (target, selector, symbol, tag) in [
        ("k->1", "2", "Part", "partw"),
        ("k:>(Protect[a];1)", "1", "Set", "wrsym"),
    ] {
        check(
            &mut core_session(),
            &format!("a=<|{target}|>;a[[{selector}]]+=Quiet[First[{{}}]]"),
            "First[List[]]",
            &[(symbol, tag)],
            &[],
        );
    }
    // A genuine change to a dependency still invalidates the old selection.
    clean(
        &mut core_session(),
        "a=<|k->1|>;a[[(idx=1;1)]]+=Quiet[Part[{9},idx]]",
        "10",
    );
}

#[test]
fn a_completed_delayed_read_survives_postfix_and_list_construction() {
    for (body, value) in [
        ("a=<|k:>First[{}]|>;a[[1]]++", "First[List[]]"),
        ("a=<|k:>First[{}]|>;a[[1]]--", "First[List[]]"),
        (
            "a=<|k:>{First[{}]}|>;AppendTo[a[[1]],2]",
            "List[First[List[]], 2]",
        ),
        (
            "a=<|k:>{First[{}]}|>;PrependTo[a[[1]],2]",
            "List[2, First[List[]]]",
        ),
        (
            "a=<|k->1|>;a[[1]]+=Quiet[First[{}]];a",
            "Association[Rule[k, Plus[1, First[List[]]]]]",
        ),
    ] {
        check(
            &mut core_session(),
            body,
            value,
            &[("First", "nofirst")],
            &[],
        );
    }
}
