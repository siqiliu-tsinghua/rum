use super::*;

#[test]
fn normalize_rules_lists_single_rules_rule_lists_and_preserves_delayedness() {
    let mut session = Session::new();

    assert_eq!(
        session
            .eval_text("NormalizeRules[x_Integer -> 1]")
            .unwrap()
            .value
            .to_string(),
        "List[Rule[Pattern[x, Blank[Integer]], 1]]"
    );

    session
        .eval_text("rules = {x_Integer -> 1, y_String :> y}")
        .unwrap();

    assert_eq!(
        session
            .eval_text("NormalizeRules[rules]")
            .unwrap()
            .value
            .to_string(),
        "List[Rule[Pattern[x, Blank[Integer]], 1], RuleDelayed[Pattern[y, Blank[String]], y]]"
    );
}

#[test]
fn inspect_rewrite_rules_reports_normalized_rules_and_delayed_flags() {
    let mut session = Session::new();
    let syntax = parse_expr("{x_Integer -> 1, y_String :> y}").unwrap();
    let expr = lower_syntax_expr(&syntax).unwrap();

    let rules = session.inspect_rewrite_rules(expr).unwrap().unwrap();

    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].lhs.to_string(), "Pattern[x, Blank[Integer]]");
    assert_eq!(rules[0].rhs.to_string(), "1");
    assert!(!rules[0].delayed);
    assert_eq!(rules[1].lhs.to_string(), "Pattern[y, Blank[String]]");
    assert_eq!(rules[1].rhs.to_string(), "y");
    assert!(rules[1].delayed);
}

#[test]
fn normalize_and_inspect_rewrite_rules_rebuild_rhs_guards() {
    let mut session = Session::new();

    assert_eq!(
        session
            .eval_text(
                "NormalizeRules[x_Integer :> Condition[body, Condition[first[x], second[x]]]]",
            )
            .unwrap()
            .value
            .to_string(),
        "List[RuleDelayed[Pattern[x, Blank[Integer]], Condition[body, Condition[first[x], second[x]]]]]"
    );

    let syntax =
        parse_expr("x_Integer :> Condition[body, Condition[first[x], second[x]]]").unwrap();
    let expr = lower_syntax_expr(&syntax).unwrap();
    let rules = session.inspect_rewrite_rules(expr).unwrap().unwrap();

    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].lhs.to_string(), "Pattern[x, Blank[Integer]]");
    assert_eq!(
        rules[0].rhs.to_string(),
        "Condition[body, Condition[first[x], second[x]]]"
    );
    assert!(rules[0].delayed);
}

#[test]
fn inspect_rewrite_rules_can_suspend_and_resume_with_host_input() {
    let mut session = Session::new();
    session
        .eval_text("ruleSource[\"Alice\"] := {x_Integer -> 1, y_String :> y}")
        .unwrap();
    session
        .eval_text("rules := ruleSource[InputString[\"name: \"]]")
        .unwrap();
    let syntax = parse_expr("rules").unwrap();
    let expr = lower_syntax_expr(&syntax).unwrap();

    let failure = session
        .inspect_rewrite_rules(expr.clone())
        .expect_err("rewrite-rule inspection should suspend on InputString");

    match failure {
        EvalError::InputRequired { request } => {
            assert_eq!(request.prompt, "name: ");
        }
        other => panic!("expected input-required inspection failure, got {other:?}"),
    }

    let rules = session
        .resume_inspect_rewrite_rules_with_input("Alice")
        .expect("resume should continue rewrite-rule inspection")
        .expect("rule source should produce normalized rules");

    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].lhs.to_string(), "Pattern[x, Blank[Integer]]");
    assert_eq!(rules[0].rhs.to_string(), "1");
    assert!(!rules[0].delayed);
    assert_eq!(rules[1].lhs.to_string(), "Pattern[y, Blank[String]]");
    assert_eq!(rules[1].rhs.to_string(), "y");
    assert!(rules[1].delayed);

    let mut uninterrupted = Session::new();
    uninterrupted
        .eval_text("ruleSource[\"Alice\"] := {x_Integer -> 1, y_String :> y}")
        .unwrap();
    uninterrupted
        .eval_text("rules := ruleSource[InputString[\"name: \"]]")
        .unwrap();
    uninterrupted.queue_input_response("Alice");
    let uninterrupted_rules = uninterrupted
        .inspect_rewrite_rules(expr)
        .expect("queued input should complete rewrite-rule inspection")
        .expect("rule source should produce normalized rules");

    assert_eq!(
        rules
            .iter()
            .map(|rule| (rule.lhs.to_string(), rule.rhs.to_string(), rule.delayed))
            .collect::<Vec<_>>(),
        uninterrupted_rules
            .iter()
            .map(|rule| (rule.lhs.to_string(), rule.rhs.to_string(), rule.delayed))
            .collect::<Vec<_>>()
    );
}

#[test]
fn suspended_rule_inspection_retires_the_cursor_at_each_reply() {
    use crate::runtime::suspension::AbandonReason;
    for stop in 0..=2 {
        let mut s = session_with_test_control_builtins();
        s.eval_text("seen=0").unwrap();
        let source = r#"(seen=1; InputString["a"]; seen=2; InputString["b"]; seen=3; {x_Integer -> 9, y_ :> y})"#;
        let expr = s.lower_text(source).unwrap();
        let mut result = s.inspect_rewrite_rules(expr);
        for (index, prompt) in ["a", "b"].iter().enumerate() {
            assert!(
                matches!(&result, Err(EvalError::InputRequired { request }) if request.prompt == *prompt),
                "{result:?}"
            );
            if index == stop {
                s.abandon_pending_suspension(AbandonReason::CancelledRequest);
                break;
            }
            result = s.resume_inspect_rewrite_rules_with_input("answer");
        }
        if stop == 2 {
            let rules = result.unwrap().unwrap();
            assert_eq!(rules.len(), 2);
            assert_eq!(rules[0].rhs.to_string(), "9");
            assert_eq!(rules[1].rhs.to_string(), "y");
        }
        assert!(s.pending_input_request().is_none());
        assert_eq!(
            s.eval_text("seen").unwrap().value.to_string(),
            (stop + 1).to_string()
        );
    }
}
