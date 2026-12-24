//! Inspect the full owner. Reading back one part can hide a lost key,
//! a changed delay, or a second guard that ran for the same position.
use super::core_session;

mod callbacks;
mod resume;

fn check(source: &str, expected: &str, prints: &[&str]) {
    let out = core_session().eval_text(source).unwrap();
    assert!(out.messages.is_empty(), "{source}: {:?}", out.messages);
    assert_eq!(out.prints, prints, "{source}");
    assert_eq!(out.value.to_string(), expected, "{source}");
}

#[test]
fn signed_positions_replace_values_and_keep_keys_in_insertion_order() {
    for (selector, expected) in [
        ("1", r#"Association[Rule["k", 9], Rule["j", 2]]"#),
        ("{1}", r#"Association[Rule["k", 9], Rule["j", 2]]"#),
        ("{{1}}", r#"Association[Rule["k", 9], Rule["j", 2]]"#),
        ("-1", r#"Association[Rule["k", 1], Rule["j", 9]]"#),
        ("{{1},{-1}}", r#"Association[Rule["k", 9], Rule["j", 9]]"#),
    ] {
        for arrow in ["->", ":>"] {
            check(
                &format!(r#"ReplacePart[<|"k"->1,"j"->2|>,{selector}{arrow}9]"#),
                expected,
                &[],
            );
        }
    }
    check(
        r#"ReplacePart[<|2->a,1->b,f[3]->c,2->d,"k"->e|>,
            {1->9,Key[1]->10,Key[f[3]]:>11,Key["k"]->12}]"#,
        r#"Association[Rule[2, 9], Rule[1, 10], Rule[f[3], 11], Rule["k", 12]]"#,
        &[],
    );
}

#[test]
fn missing_positions_and_bare_keys_do_not_run_guards_or_append() {
    for selector in [
        "2",
        "-2",
        "Key[absent]",
        r#""k""#,
        "All",
        "{1,1}",
        "{1,2}",
        "{1,_}",
        "{1,0}",
        "Span[2,4]",
        "Span[1,3]",
    ] {
        check(
            &format!(r#"ReplacePart[<|"k"->1|>,{selector}:>(9/;(Print["miss"];True))]"#),
            r#"Association[Rule["k", 1]]"#,
            &[],
        );
    }
    check("ReplacePart[<||>,_->9]", "Association[]", &[]);
}

#[test]
fn spans_visit_values_including_reverse_and_clamped_ranges() {
    for (span, expected) in [
        (
            "Span[2,3]",
            "Association[Rule[x, 1], Rule[y, 9], Rule[z, 9]]",
        ),
        (
            "Span[-1,1,-2]",
            "Association[Rule[x, 9], Rule[y, 2], Rule[z, 9]]",
        ),
        (
            "Span[All]",
            "Association[Rule[x, 9], Rule[y, 9], Rule[z, 9]]",
        ),
        (
            "Span[1,UpTo[8]]",
            "Association[Rule[x, 9], Rule[y, 9], Rule[z, 9]]",
        ),
    ] {
        for rhs in ["->9", ":>(9/;True)"] {
            check(
                &format!("ReplacePart[<|x->1,y->2,z->3|>,{span}{rhs}]"),
                expected,
                &[],
            );
        }
    }
    check(
        &format!("ReplacePart[<|x->1,y->2|>,Span[1,2,{}]->9]", isize::MAX),
        "Association[Rule[x, 9], Rule[y, 2]]",
        &[],
    );
    check(
        "ReplacePart[<|x-><|a->1,b->2|>,y-><|a->3,b->4|>|>,{Span[-1,1,-1],Span[All]}->9]",
        "Association[Rule[x, Association[Rule[a, 9], Rule[b, 9]]], Rule[y, Association[Rule[a, 9], Rule[b, 9]]]]",
        &[],
    );
    check(
        "ReplacePart[<|x->{1,2},y->{3,4}|>,{Span[All],2}->9]",
        "Association[Rule[x, List[1, 9]], Rule[y, List[3, 9]]]",
        &[],
    );
}

#[test]
fn invalid_span_fails_closed_before_any_guard_runs() {
    let source = r#"ReplacePart[<|x->1,y->2|>,{1:>(8/;(Print["guard"];True)),{1,Span[1,2,0]}->9}]"#;
    let out = core_session().eval_text(source).unwrap();
    assert_eq!(
        out.messages
            .iter()
            .map(|m| (m.symbol.as_str(), m.tag.as_str()))
            .collect::<Vec<_>>(),
        [("ReplacePart", "span")],
        "invalid span diagnostics",
    );
    assert!(out.prints.is_empty());
    assert_eq!(
        out.value.to_string(),
        r#"ReplacePart[Association[Rule[x, 1], Rule[y, 2]], List[RuleDelayed[1, Condition[8, CompoundExpression[Print["guard"], True]]], Rule[List[1, Span[1, 2, 0]], 9]]]"#
    );
}

#[test]
fn mixed_paths_use_one_step_per_value_and_positive_list_positions() {
    for path in [
        "{1,1,2,-1}",
        "{1,Key[b],2,Key[c]}",
        "{1,-1,2,1}",
        "{1,Key[b],2,-1}",
    ] {
        check(
            &format!("ReplacePart[{{<|b->{{1,<|c->2|>}}|>}}, {path}->9]"),
            "List[Association[Rule[b, List[1, Association[Rule[c, 9]]]]]]",
            &[],
        );
    }
    for path in ["{-1,1}", "{-1,Key[x]}", "{1,1,-1}", "{1,Key[x],-1}"] {
        for rhs in ["->9", r#":>(9/;(Print["miss"];True))"#] {
            check(
                &format!("ReplacePart[{{<|x->{{1,2}}|>}}, {path}{rhs}]"),
                "List[Association[Rule[x, List[1, 2]]]]",
                &[],
            );
        }
    }
    check("ReplacePart[{{1,2}},{-1,-1}->9]", "List[List[1, 9]]", &[]);
    check("ReplacePart[f[g[a,b]],{-1,-1}->9]", "f[g[a, 9]]", &[]);
}

#[test]
fn position_patterns_bind_ordinals_without_rule_or_key_descendants() {
    check(
        "ReplacePart[<|x->1,y->2|>,_->9]",
        "Association[Rule[x, 9], Rule[y, 9]]",
        &[],
    );
    check(
        "ReplacePart[<|f[k]->{1,2},8->3,x-><|a->4|>|>,{i_,j_}:>p[i,j]]",
        "Association[Rule[f[k], List[p[1, 1], p[1, 2]]], Rule[8, 3], Rule[x, Association[Rule[a, p[3, 1]]]]]",
        &[],
    );
    check(
        "ReplacePart[<|x->1,y->2|>,i_:>(p[i]/;(Print[i];i==2))]",
        "Association[Rule[x, 1], Rule[y, p[2]]]",
        &["2", "1"],
    );
    check("ReplacePart[{1,2},_->9]", "List[9, 9]", &[]);
}

#[test]
fn heads_address_the_original_container_and_value_heads() {
    for heads in ["", ",Heads->True"] {
        check(
            &format!("ReplacePart[<|x->1|>,0->f{heads}]"),
            "f[Rule[x, 1]]",
            &[],
        );
        check(
            &format!("ReplacePart[<|x->a[1],y->2|>,{{i_,0}}->g{heads}]"),
            "Association[Rule[x, g[1]], Rule[y, 2]]",
            &[],
        );
    }
    check(
        "ReplacePart[<|x->1|>,0->f,Heads->False]",
        "Association[Rule[x, 1]]",
        &[],
    );
    check(
        "ReplacePart[<|x->a[1]|>,{1,0}->g,Heads->False]",
        "Association[Rule[x, a[1]]]",
        &[],
    );
    check(
        "ReplacePart[<|x->1|>,i_:>p[i],Heads->True]",
        "p[0][Rule[x, p[1]]]",
        &[],
    );
    check(
        "ReplacePart[f[a,b],i_:>p[i],Heads->True]",
        "p[0][p[1], p[2]]",
        &[],
    );
    check(
        "ReplacePart[f[a,b],i_:>p[i],Heads->False]",
        "f[p[1], p[2]]",
        &[],
    );
}

#[test]
fn subsequent_rules_see_the_previous_value_or_changed_head() {
    for (rules, result) in [
        ("{1->9,2->10}", "Association[Rule[x, 9], Rule[y, 10]]"),
        (
            "{1->f[1,2],{1,2}->9}",
            "Association[Rule[x, f[1, 9]], Rule[y, 2]]",
        ),
        (
            "{1-><|b->3|>,{1,1}->9}",
            "Association[Rule[x, Association[Rule[b, 9]]], Rule[y, 2]]",
        ),
        (
            "{1-><|k->{2,3}|>,{1,1,2}->7,{1,Key[k],1}->8}",
            "Association[Rule[x, Association[Rule[k, List[8, 7]]]], Rule[y, 2]]",
        ),
        ("{1->9,0->f}", "f[Rule[x, 9], Rule[y, 2]]"),
        ("{0->f,1->9}", "f[9, Rule[y, 2]]"),
    ] {
        check(&format!("ReplacePart[<|x->1,y->2|>,{rules}]"), result, &[]);
    }
}

#[test]
fn wide_held_owners_keep_distinct_long_keys_and_resolve_late_duplicates() {
    // The last two compound keys agree past the bounded prefix used for hashing.
    let common = "1,".repeat(18);
    let left = format!("f[{common}x]");
    let right = format!("f[{common}y]");
    let rules = (1..=17)
        .map(|i| format!("{i}->{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let prefix = (1..=17)
        .map(|i| format!("Rule[{i}, {i}]"))
        .collect::<Vec<_>>()
        .join(", ");
    let key = |name| format!("f[{}{}]", "1, ".repeat(18), name);
    for (extra, first) in [
        ("".to_owned(), 1),
        (format!(",{left}:>3"), 3),
        (format!(",{{{left}:>3}}"), 3),
    ] {
        check(
            &format!("ReplacePart[Hold[<|{rules},{left}:>1,{right}:>2{extra}|>],{{1,-1}}->9]"),
            &format!(
                "Hold[Association[{prefix}, RuleDelayed[{}, {first}], Rule[{}, 9]]]",
                key("x"),
                key("y")
            ),
            &[],
        );
    }
}
