use super::core_session;

mod callbacks;

fn check(source: &str, expected: &str, prints: &[&str]) {
    let out = core_session().eval_text(source).unwrap();
    assert!(out.messages.is_empty(), "{source}: {:?}", out.messages);
    assert_eq!(out.prints, prints, "callback order for {source}");
    assert_eq!(out.value.to_string(), expected, "whole result for {source}");
}

#[test]
fn signed_positions_keep_the_owner() {
    for position in ["1", "{1}", "-2", "Key[\"k\"]", "\"k\"", "{\"k\"}"] {
        check(
            &format!(r#"ReplaceAt[<|"k"->1,"j"->2|>, _->9, {position}]"#),
            r#"Association[Rule["k", 9], Rule["j", 2]]"#,
            &[],
        );
    }
    for position in ["2", "{2}", "-1", "{-1}"] {
        check(
            &format!("ReplaceAt[<|a->1,b->2|>, _->9, {position}]"),
            "Association[Rule[a, 1], Rule[b, 9]]",
            &[],
        );
    }
}

#[test]
fn rules_match_values_in_insertion_order() {
    for position in ["All", "Span[1,2]", "Span[All]", "Span[2,1,-1]"] {
        check(
            &format!("ReplaceAt[<|z->1,a:>2,z->3|>, n_Integer:>hit[n], {position}]"),
            "Association[Rule[z, hit[3]], RuleDelayed[a, hit[2]]]",
            &[],
        );
    }
    check(
        "ReplaceAt[_->f[], Span[1,UpTo[6],2]][<|b->1,a->2,c->3|>]",
        "Association[Rule[b, f[]], Rule[a, 2], Rule[c, f[]]]",
        &[],
    );
    check(
        "ReplaceAt[<|a->1,b->2|>, _Rule->bad, All]",
        "Association[Rule[a, 1], Rule[b, 2]]",
        &[],
    );
}

#[test]
fn mixed_steps_descend_through_values() {
    for spec in [
        "{1,-1,1,2}",
        "{-1,1,Key[b],-1}",
        "{1,\"a\",1,-1}",
        "{1,Key[\"a\"],-1,2}",
    ] {
        check(
            &format!(r#"ReplaceAt[{{<|"a"-><|b->{{1,2}}|>|>}}, _->9, {spec}]"#),
            r#"List[Association[Rule["a", Association[Rule[b, List[1, 9]]]]]]"#,
            &[],
        );
    }
    for spec in [
        "{All,2}",
        "{{1,Key[b]},-1}",
        "{{{1},-1},2}",
        "{Span[-1,1,-1],2}",
    ] {
        check(
            &format!("ReplaceAt[<|a->f[1,2],b:>{{3,4}}|>, _->9, {spec}]"),
            "Association[Rule[a, f[1, 9]], RuleDelayed[b, List[3, 9]]]",
            &[],
        );
    }
    check(
        "ReplaceAt[f[<|a->1|>,<|b->2|>], _->9, {All,1}]",
        "f[Association[Rule[a, 9]], Association[Rule[b, 9]]]",
        &[],
    );
    check(
        "ReplaceAt[<|a->f[1]|>, f->g, {1,0}]",
        "Association[Rule[a, g[1]]]",
        &[],
    );
}

#[test]
fn positions_are_planned_once_and_revisited_on_the_current_value() {
    for spec in ["{{1},{Key[a]}}", "{{Key[a]},{-2}}", "{{1},{1}}"] {
        check(
            &format!("ReplaceAt[<|a->1,b->2|>, {{1->2,2->3}}, {spec}]"),
            "Association[Rule[a, 3], Rule[b, 2]]",
            &[],
        );
    }
    for (source, expected) in [
        (
            "ReplaceAt[{f[1]}, {f[1]-><|k->2|>, _->9}, {{1},{1,1}}]",
            "List[Association[Rule[k, 9]]]",
        ),
        (
            "ReplaceAt[{<|k->2|>}, {_Association->f[1], _->9}, {{1},{1,1}}]",
            "List[f[9]]",
        ),
        (
            "ReplaceAt[<|a->f[1]|>, {f[_]->3,_ ->9}, {{1},{1,1}}]",
            "Association[Rule[a, 3]]",
        ),
        (
            "ReplaceAt[<|a->1|>, {1->f[1],_ ->9}, {{1},{1,1}}]",
            "Association[Rule[a, f[1]]]",
        ),
        (
            "ReplaceAt[<|a->1|>, n_Integer:>n+1, {{1},{1}}]",
            "Association[Rule[a, 2]]",
        ),
        (
            "ReplaceAt[f[g[a]], {g[_]->5,Integer->h}, {{1},{1,0}}]",
            "f[h[]]",
        ),
        ("ReplaceAt[<|a->1|>, _->9, {}]", "9"),
        ("ReplaceAt[<|a->1|>, Association->h, 0]", "h[Rule[a, 1]]"),
    ] {
        check(source, expected, &[]);
    }
}

#[test]
fn no_path_never_visits_a_rule_or_a_key() {
    for spec in [
        "3",
        "-3",
        "Key[c]",
        "\"missing\"",
        "{1,1}",
        "{2,0}",
        "Span[1,2,0]",
        "Span[3,4]",
    ] {
        check(
            &format!("ReplaceAt[<|a->1,b:>2|>, _ :> (bad/;(Print[1];True)), {spec}]"),
            "Association[Rule[a, 1], RuleDelayed[b, 2]]",
            &[],
        );
    }
    check(
        "ReplaceAt[<|a->{1},b->{2}|>, _->9, {{1,3},1}]",
        "Association[Rule[a, List[1]], Rule[b, List[2]]]",
        &[],
    );
    check(
        "ReplaceAt[<|a->1,b->2|>, _->9, {{3},{2}}]",
        "Association[Rule[a, 1], Rule[b, 9]]",
        &[],
    );
}

#[test]
fn unsupported_positions_rules_and_arity_keep_the_original_call() {
    for (args, tag, expected) in [
        (",_->9,bad", "argform", ", Rule[Blank[], 9], bad"),
        (
            ",_->9,Other`Key[a]",
            "argform",
            ", Rule[Blank[], 9], Other`Key[a]",
        ),
        (
            ",_->9,Span[x,2]",
            "argform",
            ", Rule[Blank[], 9], Span[x, 2]",
        ),
        (",bad,1", "argform", ", bad, 1"),
        ("", "argtu", ""),
    ] {
        let source = format!("ReplaceAt[<|a->1|>{args}]");
        let out = core_session().eval_text(&source).unwrap();
        assert_eq!(out.messages.len(), 1, "{source}");
        assert_eq!(out.messages[0].symbol, "ReplaceAt");
        assert_eq!(out.messages[0].tag, tag);
        assert_eq!(
            out.value.to_string(),
            format!("ReplaceAt[Association[Rule[a, 1]]{expected}]")
        );
    }
}

#[test]
fn nonmatching_rules_and_missing_paths_skip_writeback() {
    for (rule, position) in [
        ("_Rule->bad", "All"),
        ("_->bad", "Key[absent]"),
        ("_ :> (bad /; False)", "-1"),
        ("_->bad", "{1,1}"),
    ] {
        check(
            &format!("ReplaceAt[<|a->1,b:>2|>, {rule}, {position}]"),
            "Association[Rule[a, 1], RuleDelayed[b, 2]]",
            &[],
        );
    }
}

#[test]
fn held_rule_bundles_only_rebuild_on_a_match() {
    for spec in ["{1,-1}", "{1,Key[b]}"] {
        check(
            &format!("ReplaceAt[Hold[Association[{{a->1,b:>2,a->3}}]], 2->9, {spec}]"),
            "Hold[Association[Rule[a, 3], RuleDelayed[b, 9]]]",
            &[],
        );
    }
    check(
        "ReplaceAt[Hold[Association[{a->1,b:>2,a->3}]], _String->9, {1,-2}]",
        "Hold[Association[List[Rule[a, 1], RuleDelayed[b, 2], Rule[a, 3]]]]",
        &[],
    );
    check(
        "ReplaceAt[<|x:>Association[{a->1,b:>2,a->3}]|>, n_Integer:>h[n], {1,All}]",
        "Association[RuleDelayed[x, Association[Rule[a, h[3]], RuleDelayed[b, h[2]]]]]",
        &[],
    );
    check(
        "ReplaceAt[Other`Association[k->1], _->9, 1]",
        "Other`Association[9]",
        &[],
    );
}

#[test]
fn changed_heads_and_ancestors_use_current_value_slots() {
    for (source, expected) in [
        (
            "ReplaceAt[<|a->1,b->2|>,{Association->f,_->9},{{0},{1}}]",
            "f[9, Rule[b, 2]]",
        ),
        (
            "ReplaceAt[{<|a->1,b->2|>}, {Association->f,_->9}, {1,{1,0,2}}]",
            "List[f[Rule[a, 9], 9]]",
        ),
        (
            "ReplaceAt[<|a-><|x->1|>|>, {_Association->f[g[h]],_->9}, {{},{1,1}}]",
            "f[g[9]]",
        ),
        (
            "ReplaceAt[f[a->1,b->2],{f->Association,_->9},{{0},{1}}]",
            "Association[Rule[a, 9], Rule[b, 2]]",
        ),
        (
            "ReplaceAt[f[a->1,b->2],{f->Association,_->9},{{0},{1,1}}]",
            "Association[Rule[a, 1], Rule[b, 2]]",
        ),
        (
            "ReplaceAt[<|a->f[1],b->2|>, {f[_]-><|j->2|>,_ ->9}, {{Key[a]},{1,1}}]",
            "Association[Rule[a, Association[Rule[j, 9]]], Rule[b, 2]]",
        ),
        (
            "ReplaceAt[{<|a->1,b->2|>}, {_Association->f[p,q], _->9}, {{1},{1,Key[b]}}]",
            "List[f[p, 9]]",
        ),
    ] {
        check(source, expected, &[]);
    }
}

#[test]
fn repairing_a_held_bundle_can_redirect_a_later_path() {
    // The first edit completes a rule bundle. The second path now passes
    // through two values and reaches the argument of h, even if it is a rule.
    for arg in ["r->w", "w"] {
        check(
            &format!(
                "ReplaceAt[Hold[Association[{{{{{{bad}}}}}},b-><|x->1,y->h[{arg}]|>]],\
                 {{bad->(a->2), _->9}},{{{{1,1,1,1,1}},{{1,2,2,1}}}}]"
            ),
            "Hold[Association[Rule[a, 2], Rule[b, Association[Rule[x, 1], Rule[y, h[9]]]]]]",
            &[],
        );
    }
}
