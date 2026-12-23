//! ReleaseHold prepares once, cuts at the outermost wrapper on each path,
//! then gives the rebuilt expression to the ordinary evaluator.
use super::*;

fn check(source: &str, expected: &str, prints: &[&str]) {
    let mut session = Session::new();
    install_core(&mut session);
    let out = session.eval_text(source).unwrap();
    assert_eq!(out.prints, prints, "effects of {source}");
    assert!(out.messages.is_empty(), "{source} {:?}", out.messages);
    assert_eq!(out.value.to_string(), expected, "{source}");
}

#[test]
fn release_hold_prepares_normally() {
    check("Attributes[ReleaseHold]", "List[Protected]", &[]);
    check("s=Hold[1+1];ReleaseHold[s]", "2", &[]);
    check("f[x_]:=Hold[x+1];ReleaseHold[f[2]]", "3", &[]);
    check("s=Hold[1+2];ReleaseHold[Evaluate[s]]", "3", &[]);
    check("ReleaseHold[Unevaluated[Hold[1+1]]]", "2", &[]);
    check("ReleaseHold[Unevaluated[1+1]]", "2", &[]);
    check("r=ReleaseHold;r[Hold[2+3]]", "5", &[]);
    check(
        "TagSetDelayed[t,ReleaseHold[t],19];ReleaseHold[t]",
        "19",
        &[],
    );
    check(
        r#"ReleaseHold[HoldFirst[Print["first"],Print["second"]]]"#,
        "Sequence[Null, Null]",
        &["second", "first"],
    );
}

#[test]
fn release_hold_below_the_root() {
    check("ReleaseHold[f[Hold[1+2]]]", "f[3]", &[]);
    check("ReleaseHold[Hold[Plus][1,2]]", "3", &[]);
    check(
        "ReleaseHold[f[g[Hold[1+1]],Hold[Hold[2+2]]]]",
        "f[g[2], Hold[Plus[2, 2]]]",
        &[],
    );
    check(
        "ReleaseHold[{HoldForm[1+1],HoldComplete[2+1],HoldPattern[f[x_Integer]]}]",
        "List[2, 3, f[Pattern[x, Blank[Integer]]]]",
        &[],
    );
    check("ReleaseHold[1+2]", "3", &[]);
}

#[test]
fn release_hold_stops_at_each_cut() {
    check("ReleaseHold[Hold[Hold[1+1]]]", "Hold[Plus[1, 1]]", &[]);
    check(
        "ReleaseHold[Hold[f[Hold[1+1]]]]",
        "f[Hold[Plus[1, 1]]]",
        &[],
    );
    check(
        "f[x_]:=Hold[x+1];ReleaseHold[Hold[f[2]]]",
        "Hold[Plus[2, 1]]",
        &[],
    );
    check(
        "FullForm[ReleaseHold[Hold[HoldForm[1+1]]]]",
        r#""HoldForm[Plus[1, 1]]""#,
        &[],
    );
    check("ReleaseHold[ReleaseHold[Hold[Hold[1+1]]]]", "2", &[]);
    check("ReleaseHold[Hold[ReleaseHold[Hold[1+1]]]]", "2", &[]);
}

#[test]
fn release_hold_respects_the_parent() {
    check(
        "SetAttributes[h,HoldAll];ReleaseHold[h[Hold[1+1]]]",
        "h[Plus[1, 1]]",
        &[],
    );
    check(
        r#"SetAttributes[h,HoldAllComplete];ReleaseHold[h[Hold[Print["hidden"]]]]"#,
        r#"h[Print["hidden"]]"#,
        &[],
    );
    check(
        r#"ReleaseHold[x:>Hold[Print["later"]]]"#,
        r#"RuleDelayed[x, Print["later"]]"#,
        &[],
    );
    check(
        r#"ReleaseHold[<|"k"->Hold[1+1],"d":>Hold[Print["later"]]|>]"#,
        r#"Association[Rule["k", 2], RuleDelayed["d", Print["later"]]]"#,
        &[],
    );
    check(
        r#"Catch[ReleaseHold[WithCleanup[Hold[Throw[7]],Print["done"]]]]"#,
        "7",
        &["done"],
    );
    check(
        r#"Catch[ReleaseHold[Hold[WithCleanup[Throw[8],Print["done"]]]]]"#,
        "8",
        &["done"],
    );
}

#[test]
fn release_hold_sequences() {
    check("ReleaseHold[Hold[]]", "Sequence[]", &[]);
    check("ReleaseHold[Hold[1+1,2+2]]", "Sequence[2, 4]", &[]);
    check(
        "ReleaseHold[{Hold[1+1,2+2],Hold[],9}]",
        "List[2, 4, 9]",
        &[],
    );
    check(
        "SetAttributes[h,SequenceHold];ReleaseHold[h[Hold[1,2],Hold[]]]",
        "h[Sequence[1, 2], Sequence[]]",
        &[],
    );
    check("ReleaseHold[Sequence[Hold[1+1]]]", "2", &[]);
    check("ReleaseHold[{Hold[Nothing],1}]", "List[1]", &[]);
}

#[test]
fn release_hold_preserves_data() {
    check("ReleaseHold[Global`Hold[1+2]]", "Hold[3]", &[]);
    check("ReleaseHold[other`Hold[Hold[1+1]]]", "other`Hold[2]", &[]);
    check("ReleaseHold[Defer[1+1]]", "Defer[2]", &[]);
    check(
        "FullForm[ReleaseHold[LazyTable[Hold[i+1],{i,2}]]]",
        r#""LazyList[LazyTake[LazyMap[Function[i, Hold[Plus[i, 1]]], LazyRange[1, 1]], 2]]""#,
        &[],
    );
}

#[test]
fn release_hold_validates_prepared_arity_once() {
    for (source, expected, count, printed) in [
        ("ReleaseHold[]", "ReleaseHold[]", 0, &[][..]),
        ("ReleaseHold[Sequence[]]", "ReleaseHold[]", 0, &[]),
        (
            "x=1;ReleaseHold[Unevaluated[x],2]",
            "ReleaseHold[x, 2]",
            2,
            &[],
        ),
        (
            "{ReleaseHold[x,2],x=2}",
            "List[ReleaseHold[x, 2], 2]",
            2,
            &[],
        ),
        (
            r#"f[x_]/;(Print[x];False):=1;ReleaseHold[f[1],2+3]"#,
            "ReleaseHold[f[1], 5]",
            2,
            &["1"],
        ),
        (
            r#"f[x_]/;(Print[x];False):=1;ReleaseHold[Unevaluated[f[1]],2+3]"#,
            "ReleaseHold[f[1], 5]",
            2,
            &[],
        ),
        (
            "ReleaseHold[Sequence[Quiet[{1}[[3]]],Hold[2]]]",
            "ReleaseHold[Part[List[1], 3], Hold[2]]",
            2,
            &[],
        ),
        (
            "ReleaseHold[Sequence[],Quiet[{1}[[3]]],Sequence[Quiet[{2}[[4]]],12],Quiet[{3}[[5]]]]",
            "ReleaseHold[Part[List[1], 3], Part[List[2], 4], 12, Part[List[3], 5]]",
            4,
            &[],
        ),
        (
            "ReleaseHold[Sequence[Hold[1],Hold[2]]]",
            "ReleaseHold[Hold[1], Hold[2]]",
            2,
            &[],
        ),
        (
            r#"ReleaseHold[Print["a"],Print["b"],1+1]"#,
            "ReleaseHold[Null, Null, 2]",
            3,
            &["a", "b"],
        ),
        (
            r#"ReleaseHold[Evaluate[Print["a"]],2]"#,
            "ReleaseHold[Null, 2]",
            2,
            &["a"],
        ),
        (
            r#"ReleaseHold[Unevaluated[Print["raw"]],2]"#,
            r#"ReleaseHold[Print["raw"], 2]"#,
            2,
            &[],
        ),
    ] {
        let mut session = Session::new();
        install_core(&mut session);
        let out = session.eval_text(source).unwrap();
        assert_eq!(out.value.to_string(), expected, "{source}");
        assert_eq!(out.prints, printed, "{source}");
        assert_eq!(out.messages.len(), 1, "{source} {:?}", out.messages);
        let message = &out.messages[0];
        assert_eq!(message.symbol, "ReleaseHold");
        assert_eq!(message.tag, "argx");
        assert_eq!(
            message.text,
            format!("expected exactly 1 argument(s), got {count}")
        );
    }
}

#[test]
fn release_hold_keeps_occurrences_when_a_parent_uses_live_attributes() {
    check(
        "SetAttributes[f,SequenceHold];ReleaseHold[g[1,f[Hold[Evaluate[Quiet[{1}[[3]]]],2]],3]]",
        "g[1, f[Sequence[Part[List[1], 3], 2]], 3]",
        &[],
    );
    check(
        "SetAttributes[f,SequenceHold];ReleaseHold[f[Quiet[{1}[[idx]]],Hold[idx=1]]]",
        "f[1, 1]",
        &[],
    );
}

#[test]
fn release_hold_keeps_occurrences_when_a_head_resolves_to_system() {
    check(
        "ReleaseHold[{Hold[f=List],f[Quiet[{1}[[3]]],Hold[2]]}]",
        "List[List, List[Part[List[1], 3], 2]]",
        &[],
    );
}

#[test]
fn release_hold_forwards_only_completed_occurrences() {
    for (source, expected) in [
        ("ReleaseHold[Quiet[{1}[[3]]]]", "Part[List[1], 3]"),
        (
            "ReleaseHold[{Quiet[{1}[[3]]],Hold[2+2]}]",
            "List[Part[List[1], 3], 4]",
        ),
        (
            "ReleaseHold[Hold[Evaluate[Quiet[{1}[[3]]]]]]",
            "Part[List[1], 3]",
        ),
        (
            "ReleaseHold[f[Hold[Evaluate[Quiet[{1}[[3]]]]]]]",
            "f[Part[List[1], 3]]",
        ),
        (
            "ReleaseHold[HoldFirst[1,Quiet[{1}[[3]]]]]",
            "Sequence[1, Part[List[1], 3]]",
        ),
        (
            "ReleaseHold[HoldFirst[Sequence[],Quiet[{1}[[3]]],Sequence[Quiet[{2}[[4]]],12],Quiet[{3}[[5]]]]]",
            "Sequence[Part[List[1], 3], Part[List[2], 4], 12, Part[List[3], 5]]",
        ),
        ("ReleaseHold[Quiet[Part[{5},Hold[1]]]]", "5"),
        (
            "ReleaseHold[Hold[Sequence[],Evaluate[Quiet[{1}[[3]]]]]]",
            "Part[List[1], 3]",
        ),
        (
            "ReleaseHold[Hold[Sequence[1,2],Evaluate[Quiet[{1}[[3]]]]]]",
            "Sequence[1, 2, Part[List[1], 3]]",
        ),
        (
            "ReleaseHold[HoldFirst[Sequence[],Quiet[{1}[[3]]]]]",
            "Part[List[1], 3]",
        ),
        (
            "ReleaseHold[HoldRest[Sequence[Quiet[{1}[[3]]],2],3]]",
            "Sequence[Part[List[1], 3], 2, 3]",
        ),
        (
            "ReleaseHold[Unevaluated[Sequence[]],Quiet[Part[{1},3]]]",
            "Part[List[1], 3]",
        ),
        (
            "ReleaseHold[Hold[Evaluate[Quiet[{1}[[3]]]],1]]",
            "Sequence[Part[List[1], 3], 1]",
        ),
        (
            "ReleaseHold[Hold[Evaluate[Quiet[First[{}]]]]]",
            "First[List[]]",
        ),
        (
            "ReleaseHold[Hold[Evaluate[Quiet[Part[{1},Hold[1]]]]]]",
            "Part[List[1], Hold[1]]",
        ),
        (
            "ReleaseHold[Quiet[ReleaseHold[Sequence[1,2]]]]",
            "ReleaseHold[1, 2]",
        ),
        ("ReleaseHold[{Quiet[{5}[[idx]]],Hold[idx=1]}]", "List[5, 1]"),
    ] {
        check(source, expected, &[]);
    }
    let mut session = Session::new();
    install_core(&mut session);
    let out = session
        .eval_text("ReleaseHold[{Quiet[{1}[[3]]],Hold[{1}[[3]]]}]")
        .unwrap();
    assert_eq!(
        out.value.to_string(),
        "List[Part[List[1], 3], Part[List[1], 3]]"
    );
    assert_eq!(out.messages.len(), 1, "{:?}", out.messages);
    assert_eq!(out.messages[0].tag, "partw");
}
