use super::check;

#[test]
fn keyed_positional_and_pattern_rivals_share_one_claim() {
    for (earlier, later) in [
        ("1", "Key[x]"),
        ("Key[x]", "-2"),
        ("Key[x]", "1"),
        ("{1}", "{Key[x]}"),
        ("Key[x]", "Span[1,1]"),
        ("Key[x]", "{i_?OddQ}"),
    ] {
        for (guard, winner, prints) in [
            ("True", "9", &["late"][..]),
            ("False", "8", &["late", "early"][..]),
        ] {
            check(
                &format!(
                    r#"ReplacePart[<|x->1,y->2|>,{{
                    {earlier}:>(8/;(Print["early"];True)),
                    {later}:>(9/;(Print["late"];{guard}))}}]"#
                ),
                &format!("Association[Rule[x, {winner}], Rule[y, 2]]"),
                prints,
            );
        }
    }
    check(
        r#"ReplacePart[<|x->1|>,{{1},{-1},{Key[x]}}:>(9/;(Print["once"];True))]"#,
        "Association[Rule[x, 9]]",
        &["once"],
    );
}

#[test]
fn evaluation_order_and_delayed_insertion_are_preserved() {
    check(
        r#"ReplacePart[<|x->1,y->2|>,{
          1->(Print["first"];8),2->(Print["second"];10),
          1:>(Print["unused"];7),Key[x]:>(Print["winner"];9)}]"#,
        "Association[Rule[x, 9], Rule[y, 10]]",
        &["first", "second", "winner"],
    );
    check(
        r#"ReplacePart[Hold[<|x->1,y:>2|>],{1,i_}:>(Print[i];p[i])]"#,
        "Hold[Association[Rule[x, CompoundExpression[Print[1], p[1]]], Rule[y, CompoundExpression[Print[2], p[2]]]]]",
        &[],
    );
}

#[test]
fn writeback_keeps_untouched_delays_and_aliases_and_skips_old_bodies() {
    for selector in ["1", "Key[x]", "-2"] {
        check(
            &format!(
                r#"a=<|x:>(Print["old"];1),y:>(Print["keep"];2)|>;b=a;
                {{ReplacePart[a,{selector}:>(Print["new"];9)],b}}"#
            ),
            r#"List[Association[Rule[x, 9], RuleDelayed[y, CompoundExpression[Print["keep"], 2]]], Association[RuleDelayed[x, CompoundExpression[Print["old"], 1]], RuleDelayed[y, CompoundExpression[Print["keep"], 2]]]]"#,
            &["new"],
        );
    }
    check(
        "ReplacePart[<|a:>Association[{x->1,y:>2,x->3}]|>,{1,-1}->9]",
        "Association[Rule[a, Association[Rule[x, 3], Rule[y, 9]]]]",
        &[],
    );
}

#[test]
fn reverse_selection_runs_guards_in_reverse_span_order() {
    // Only the first guard accepts. The count also catches a skipped miss
    // or a second visit to any value.
    for (span, owner) in [
        (
            "Span[1,3]",
            "Association[Rule[x, 1], Rule[y, 2], Rule[z, 9]]",
        ),
        (
            "Span[-1,1,-1]",
            "Association[Rule[x, 9], Rule[y, 2], Rule[z, 3]]",
        ),
    ] {
        check(
            &format!("n=0;{{ReplacePart[<|x->1,y->2,z->3|>,{span}:>(9/;(n=n+1;n==1))],n}}"),
            &format!("List[{owner}, 3]"),
            &[],
        );
    }
}

#[test]
fn an_ancestor_supersedes_its_descendant_within_one_rule() {
    for specs in [
        "{{1},{1,2}}",
        "{{1,2},{1}}",
        "{{Key[x]},{1,2}}",
        "{{1,2},{Key[x]}}",
    ] {
        for rule in ["->f[3,4]", ":>(f[3,4]/;True)"] {
            check(
                &format!("ReplacePart[<|x->{{1,2}},y->0|>,{specs}{rule}]"),
                "Association[Rule[x, f[3, 4]], Rule[y, 0]]",
                &[],
            );
        }
    }
}
