use super::*;

const ASSOC: &str = "expected a nonzero machine-sized integer, string or Key[expr] Part selector for an Association, got ";
const LIST: &str = "expected a positive machine-sized integer Part selector, got ";

#[test]
fn invalid_forms_identify_the_container_and_never_append() {
    let mut s = core_session();
    clean(&mut s, "a=<|k->{2}|>;", "Null");
    let overflow = (isize::MAX as u128 + 1).to_string();
    let underflow = (isize::MIN as i128 - 1).to_string();
    for (source, shown) in [
        ("0", "0"),
        ("All", "All"),
        ("1;;2", "Span[1, 2]"),
        ("{1}", "List[1]"),
        ("{1,2}", "List[1, 2]"),
        ("x", "x"),
        ("1/2", "1/2"),
        ("f[1]", "f[1]"),
        ("Global`Key[k]", "Key[k]"),
        (&overflow, &overflow),
        (&underflow, &underflow),
    ] {
        check(
            &mut s,
            &format!("a[[{source}]]=7"),
            "7",
            &[("Set", "argform", &format!("{ASSOC}{shown}"))],
            &[],
        );
    }
    for selector in ["0", "-1", "\"k\"", "Key[k]", "All", &overflow] {
        check(
            &mut s,
            &format!("a[[1,{selector}]]=7"),
            "7",
            &[("Set", "argform", &format!("{LIST}{selector}"))],
            &[],
        );
    }
    clean(&mut s, "a", "Association[Rule[k, List[2]]]");
}

#[test]
fn signed_bounds_quote_the_failed_subcontainer() {
    for index in [2, -2, isize::MIN, isize::MAX] {
        check(
            &mut core_session(),
            &format!("a={{<|k->0|>}};a[[1,{index}]]=9"),
            "9",
            &[(
                "Part",
                "partw",
                &format!("Part {index} of Association[Rule[k, 0]] does not exist."),
            )],
            &[],
        );
    }
    check(
        &mut core_session(),
        "a=<||>;a[[-1]]=9",
        "9",
        &[("Part", "partw", "Part -1 of Association[] does not exist.")],
        &[],
    );
}

#[test]
fn ancestors_win_after_the_transition_and_list_prevalidation_survives() {
    for (source, symbol, tag, text) in [
        (
            r#"a=<||>;a[["new","x"]]=9"#,
            "Set",
            "kval",
            r#"The value for the key "new" does not exist."#,
        ),
        (
            "a={<||>};a[[1,Key[f[2]],0]]=9",
            "Set",
            "kval",
            "The value for the key f[2] does not exist.",
        ),
        (
            "a=<|k->{1}|>;a[[-1,2,All]]=9",
            "Part",
            "partw",
            "Part 2 of List[1] does not exist.",
        ),
        (
            "a=<|k->0|>;a[[2,All]]=9",
            "Part",
            "partw",
            "Part 2 of Association[Rule[k, 0]] does not exist.",
        ),
        (
            "a=<|k->0|>;i=1;a[[i,All]]=9",
            "Part",
            "partd",
            "Part specification Part[Association[Rule[k, 0]], 1, All] is longer than depth of object.",
        ),
        (
            "a={<|k->f[1]|>};a[[1,1,0]]=9",
            "Set",
            "argform",
            "expected a List or Association at this level of the Part path, got f[1]",
        ),
        (
            "a={f[7]};a[[1,1]]=9",
            "Set",
            "argform",
            "expected a plain List at every level of the Part path, got f[7]",
        ),
        (
            "a={f[7]};a[[1,2]]=9",
            "Part",
            "partw",
            "Part 2 of f[7] does not exist.",
        ),
        (
            "a={<||>};a[[All,1]]=9",
            "Set",
            "argform",
            "expected a positive machine-sized integer Part selector, got All",
        ),
        (
            "a={1};a[[2,Key[k]]]=9",
            "Set",
            "argform",
            "expected a positive machine-sized integer Part selector, got Key[k]",
        ),
        (
            "a={1};a[[1,0]]=9",
            "Set",
            "argform",
            "expected a positive machine-sized integer Part selector, got 0",
        ),
        (
            "a=Association[bad];a[[1]]=9",
            "Set",
            "argform",
            "expected a plain List at every level of the Part path, got Association[bad]",
        ),
    ] {
        check(
            &mut core_session(),
            source,
            "9",
            &[(symbol, tag, text)],
            &[],
        );
    }
}

#[test]
fn delayed_bodies_are_never_run_to_find_a_container() {
    let mut s = core_session();
    check(
        &mut s,
        "a=<|k:>{1,Print[2]}|>;a[[1,1]]=9",
        "9",
        &[(
            "Set",
            "argform",
            "cannot descend through a delayed List value in a Part assignment",
        )],
        &[],
    );
    clean(
        &mut s,
        "a",
        "Association[RuleDelayed[k, List[1, Print[2]]]]",
    );
    check(
        &mut s,
        "a=<|k:>(Print[1];<|j->0|>)|>;a[[Key[k],Key[j]]]=9",
        "9",
        &[(
            "Set",
            "argform",
            "expected a List or Association at this level of the Part path, got CompoundExpression[Print[1], Association[Rule[j, 0]]]",
        )],
        &[],
    );
    clean(
        &mut s,
        "a",
        "Association[RuleDelayed[k, CompoundExpression[Print[1], Association[Rule[j, 0]]]]]",
    );
}

#[test]
fn independent_messages_are_ordered_and_respect_check_and_quiet() {
    let mut s = core_session();
    let first = (
        "First",
        "nofirst",
        "List[] has zero length and no first element.",
    );
    check(
        &mut s,
        "a=<|k->0|>;a[[(First[{}];Key[])]]=(First[{}];7)",
        "7",
        &[
            first,
            first,
            (
                "Key",
                "argx",
                "Key called with 0 arguments; 1 argument is expected.",
            ),
            ("Set", "argform", &format!("{ASSOC}Key[]")),
        ],
        &[],
    );
    check(
        &mut s,
        "Check[a[[f[1]]]=9,fallback]",
        "fallback",
        &[("Set", "argform", &format!("{ASSOC}f[1]"))],
        &[],
    );
    clean(&mut s, "Check[Quiet[a[[f[1]]]=9],fallback]", "9");
    clean(&mut s, "a", "Association[Rule[k, 0]]");
}

#[test]
fn adjacent_assignment_routes_keep_their_own_contracts() {
    let mut s = core_session();
    clean(
        &mut s,
        "a=<|k->1|>;a[1]=8;a",
        "Association[Rule[k, 1], Rule[1, 8]]",
    );
    check(
        &mut s,
        "a[[1]]:=7;a",
        "Association[Rule[k, 1], Rule[1, 8]]",
        &[("SetDelayed", "wrsym", "Symbol Part is Protected.")],
        &[],
    );
    let text = "The expression f[1] cannot be used as a part specification.";
    check(
        &mut s,
        "Check[a[[f[1]]]+=9,fallback]",
        "fallback",
        &[("Part", "pkspec1", text), ("Set", "pkspec1", text)],
        &[],
    );
    clean(
        &mut s,
        "{a[[1]],a[[-1]],a[[0]],a[[Key[1]]]}",
        "List[1, 8, Association, 8]",
    );
}
