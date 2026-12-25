use super::{check, core_session};
use rum_runtime::SessionRequestError;

#[test]
fn delayed_storage_and_aliases_stay_inert() {
    for position in ["1", "Key[a]", "-2"] {
        check(
            &format!(
                r#"v=<|a:>(Print["old"];1),b:>(Print["keep"];2)|>; alias=v;
                 {{ReplaceAt[v, _ :> (Print["new"];9), {position}],alias}}"#
            ),
            concat!(
                r#"List[Association[RuleDelayed[a, CompoundExpression[Print["new"], 9]], RuleDelayed[b, CompoundExpression[Print["keep"], 2]]], "#,
                r#"Association[RuleDelayed[a, CompoundExpression[Print["old"], 1]], RuleDelayed[b, CompoundExpression[Print["keep"], 2]]]]"#,
            ),
            &[],
        );
    }
    check(
        r#"ReplaceAt[<|x:>(Print["old"];1)|>, _Integer->bad, All]"#,
        r#"Association[RuleDelayed[x, CompoundExpression[Print["old"], 1]]]"#,
        &[],
    );
    check(
        r#"ReplaceAt[<|a:>f[1]|>, n_Integer:>(Print[n];n+1), {1,1}]"#,
        "Association[RuleDelayed[a, f[CompoundExpression[Print[1], Plus[1, 1]]]]]",
        &[],
    );
}

#[test]
fn guarded_rules_follow_selector_order_before_inserted_bodies_run() {
    check(
        r#"ReplaceAt[(Print["target"];<|x->1,y->2|>),
              (Print["rule"];n_Integer:>((Print[n+10];n+10)/;(Print[n];True))),
              (Print["pos"];Span[-1,1,-1])]"#,
        "Association[Rule[x, 11], Rule[y, 12]]",
        &["target", "pos", "rule", "2", "1", "11", "12"],
    );
    check(
        r#"ReplaceAt[<|a->1,b->2|>, {n_Integer:>(no/;(Print[n];False)),
            n_Integer:>(win[n]/;(Print["yes"];True)), _->wrong}, {{-1},{Key[a]}}]"#,
        "Association[Rule[a, win[1]], Rule[b, win[2]]]",
        &["2", "yes", "1", "yes"],
    );
}

#[test]
fn target_position_rule_guards_and_rhs_resume_once() {
    let source = r#"ReplaceAt[(Print["target"];InputString["target"];<|x->1,y->2|>),
        (Print["rule"];InputString["rule"];n_Integer:>((Print[n+10];InputString["rhs"])/;
            (Print[n];MatchQ[InputString["guard"],"yes"]))),
        (Print["pos"];InputString["pos"];Span[-1,1,-1])]"#;
    let answers = [
        ("target", ""),
        ("pos", ""),
        ("rule", ""),
        ("guard", "yes"),
        ("guard", "yes"),
        ("rhs", "first"),
        ("rhs", "last"),
    ];
    let mut session = core_session();
    let mut result = session.eval_request(source);
    for (prompt, answer) in answers {
        let failure = result.expect_err("missing suspension");
        let SessionRequestError::InputRequired { request } = failure.error else {
            panic!("expected input, got {:?}", failure.error);
        };
        assert_eq!(request.prompt, prompt);
        result = session.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(done.prints, ["target", "pos", "rule", "2", "1", "11", "12"]);
    assert!(done.messages.is_empty());
    assert_eq!(
        done.value.to_string(),
        r#"Association[Rule[x, "first"], Rule[y, "last"]]"#
    );
    let mut ready = core_session();
    for (_, answer) in answers {
        ready.queue_input_response(answer);
    }
    let queued = ready.eval_request(source).unwrap();
    assert_eq!(queued.value, done.value);
    assert_eq!(queued.prints, done.prints);
    assert_eq!(queued.messages, done.messages);
}

#[test]
fn touched_delay_is_preserved_for_ordinal_and_key() {
    for spec in ["1", "Key[a]"] {
        check(
            &format!("ReplaceAt[<|a:>1,b:>2|>, _->9, {spec}]"),
            "Association[RuleDelayed[a, 9], RuleDelayed[b, 2]]",
            &[],
        );
    }
    check(
        r#"ReplaceAt[<|a:>InputString["old"],b:>InputString["keep"]|>, _->9, 1]"#,
        r#"Association[RuleDelayed[a, 9], RuleDelayed[b, InputString["keep"]]]"#,
        &[],
    );
    check(
        r#"ReplaceAt[<|a:>1,b:>2|>, n_Integer:>InputString["rhs"], All]"#,
        r#"Association[RuleDelayed[a, InputString["rhs"]], RuleDelayed[b, InputString["rhs"]]]"#,
        &[],
    );
}

#[test]
fn reverse_span_checks_guards_in_visit_order() {
    check(
        "ReplaceAt[<|a->1,b->2,c->3|>,n_Integer:>(win[n]/;(Print[n];True)),Span[-1,1,-1]]",
        "Association[Rule[a, win[1]], Rule[b, win[2]], Rule[c, win[3]]]",
        &["3", "2", "1"],
    );
    check(
        "ReplaceAt[<|a->{1},b->{2}|>,n_:>(hit[n]/;(Print[n];True)),{{2,1,2},1}]",
        "Association[Rule[a, List[hit[1]]], Rule[b, List[hit[hit[2]]]]]",
        &["2", "1", "hit[2]"],
    );
}
