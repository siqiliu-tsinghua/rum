use super::*;

#[test]
fn multi_pause_fold_feeds_each_callback_answer_to_the_next_call() {
    for callback in [
        "Function[{acc,item}, (InputString[item]; InputString[acc])]",
        "Function[(InputString[#2]; InputString[#1])]",
    ] {
        let source = format!(r#"Fold[{callback}, "seed", {{2, 1}}]"#);
        compare(
            &source,
            &[
                ("2", ""),
                ("seed", "first answer"),
                ("1", ""),
                ("first answer", "last answer"),
            ],
            text("last answer"),
        );
    }
}

#[test]
fn set_delayed_target_pauses_before_store_and_rhs_waits_for_application() {
    let source = r#"f[InputString["key"]] := InputString["body"]; f["match"]"#;
    let done = compare(
        source,
        &[("key", "match"), ("body", "result")],
        text("result"),
    );
    assert_eq!(
        done.trace
            .iter()
            .filter(|e| matches!(e, TraceEvent::DefinitionStored { .. }))
            .count(),
        1
    );
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.eval_request(source).unwrap_err();
        assert!(
            s.inspect_definition_catalog("f")
                .unwrap_or_default()
                .is_empty()
        );
        s.request_cancel_handle().cancel();
        s.finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert!(
            s.inspect_definition_catalog("f")
                .unwrap_or_default()
                .is_empty()
        );
    }
}

#[test]
fn cancelled_with_cleanup_runs_its_store_once_after_resume() {
    let source = r#"WithCleanup[(InputString["first"]; InputString["last"]), mark[0] := 7]"#;
    let direct = compare(source, &[("first", "a"), ("last", "b")], text("b"));
    let mut runs = Vec::new();
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let first = s.eval_request(source).unwrap_err();
        let last = s.resume_eval_request_with_input("a").unwrap_err();
        assert!(direct.trace.starts_with(&last.trace));
        assert!(
            s.inspect_definition_catalog("mark")
                .unwrap_or_default()
                .is_empty()
        );
        s.request_cancel_handle().cancel();
        let done = s.resume_eval_request_with_input("discard").unwrap();
        assert_eq!(
            done.termination,
            Some(rum_runtime::EvalTerminationReason::Cancelled)
        );
        assert_eq!(
            done.trace
                .iter()
                .filter(|e| matches!(e, TraceEvent::DefinitionStored { .. }))
                .count(),
            1
        );
        assert!(
            s.finish_cancelled_pending_evaluation_request()
                .unwrap()
                .is_none()
        );
        assert_eq!(s.eval_request("mark[0]").unwrap().value, int(7));
        runs.push((first, last, done, s.inspect_definition_catalog("mark")));
    }
    assert_eq!(runs[0], runs[1]);
}

#[test]
fn association_replace_keeps_every_key_on_miss_and_hit() {
    compare(
        r#"{Replace[<|a -> 1, b -> 2|>, 9 -> 0, {1}] === <|a -> 1, b -> 2|>,
            Replace[<|a -> 1, b -> 2|>, 1 -> 10, {1}] === <|a -> 10, b -> 2|>}"#,
        &[],
        list(vec![
            Expr::system_symbol("True"),
            Expr::system_symbol("True"),
        ]),
    );
}
