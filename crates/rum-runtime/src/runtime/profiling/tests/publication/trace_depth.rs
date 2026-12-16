//! The saved evaluation stack is only a prefix. Inspect raw depths as well
//! as structured output so the builder's active path cannot mask a lost caller.
use super::support::Flags;
use crate::runtime::{
    EvalError, Expr, Session, TraceEvent, model::OutputMark, profiling::logical::test_support,
};

fn trace(
    host: bool,
    armed: bool,
    queued: bool,
    setup: &str,
    source: &str,
    replies: &[(&str, &str)],
) -> (Expr, Vec<TraceEvent>, Vec<usize>) {
    let mut s = Session::new();
    for setup in setup.lines() {
        s.eval_request(setup).unwrap();
    }
    s.current_memory_limit = armed.then_some(1 << 29);
    if armed {
        s.note_accounting_arm();
    }
    s.enable_tracing(true);
    if queued {
        for (_, reply) in replies {
            s.queue_input_response(*reply);
        }
    }
    let expr = s.lower_text(source).unwrap();
    let mut result = s.evaluate(expr);
    if !queued {
        for (prompt, reply) in replies {
            assert!(
                matches!(&result, Err(EvalError::InputRequired { request }) if request.prompt == *prompt),
                "{result:?}"
            );
            if armed {
                s.assert_maintained_memory_accounting();
            }
            result = if host {
                s.resume_vm_with_input(*reply).0
            } else {
                s.resume_suspended_evaluation(*reply)
            };
        }
    }
    let value = result.unwrap();
    assert!(s.pending_input_request().is_none());
    assert!(s.evaluation_stack.is_empty());
    assert_eq!(s.evaluation_depth.get(), 0);
    if armed {
        s.assert_maintained_memory_accounting();
    }
    let (events, depths) = s.trace_pairs_after(OutputMark::START);
    (value, events, depths)
}

#[test]
fn nested_reply_depth_and_closing_pass_match_the_caller_stack() {
    let _lease = test_support::enabled();
    for mode in ["disabled", "lexical", "timing", "cache", "all"] {
        let _flags = Flags::mode(mode);
        for (source, replies, expected) in [
            (
                r#"List[1,2,3,4,5,6,Input["p"],73]"#,
                &[("p", "1+1")][..],
                &[1, 0, 0][..],
            ),
            (
                r#"Input["p"]"#,
                &[("p", r#"Input["q"]"#), ("q", "1+1")][..],
                &[2, 1, 0][..],
            ),
            (
                r#"Plus[1,Input["p"]]"#,
                &[("p", r#"Input["q"]"#), ("q", "1+1")][..],
                &[3, 2, 1, 0][..],
            ),
            (
                r#"Input["p"]"#,
                &[("p", r#"List[1+2,Input["q"]]"#), ("q", "4+5")][..],
                &[1, 2, 1, 1, 0][..],
            ),
            (
                r#"Input["p"]"#,
                &[("p", r#"1+Input["q"]"#), ("q", "4+5")][..],
                &[3, 2, 1, 0][..],
            ),
        ] {
            let queued_result = trace(false, false, true, "", source, replies);
            assert_eq!(
                queued_result.2, expected,
                "{source} {replies:?} {queued_result:?}"
            );
            for host in [false, true] {
                for armed in [false, true] {
                    for queued in [false, true] {
                        let actual = trace(host, armed, queued, "", source, replies);
                        assert_eq!(
                            actual, queued_result,
                            "{source} {replies:?} {mode} host={host} armed={armed} queued={queued}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn nested_rule_identity_and_depth_survive_reentry() {
    let _lease = test_support::enabled();
    for mode in ["disabled", "lexical", "timing", "cache", "all"] {
        let _flags = Flags::mode(mode);
        for (name, setup, source, replies, depths) in [
            (
                "unary",
                "f[x_]:=x+1",
                r#"Input["p"]"#,
                &[("p", "f[2]")][..],
                &[0, 2, 1, 0][..],
            ),
            (
                "match",
                "f[x_ /; True]:=x+1",
                r#"Input["p"]"#,
                &[("p", "f[2]")][..],
                &[0, 2, 1, 0][..],
            ),
            (
                "tag",
                "t /: h[t] := 7",
                r#"1+Input["p"]"#,
                &[("p", "h[t]")][..],
                &[1, 2, 1, 0][..],
            ),
            (
                "deep",
                "f[x_]:=x+1",
                r#"1+Input["p"]"#,
                &[("p", r#"{f[Input["q"]]}"#), ("q", "1+2")][..],
                &[5, 4, 2, 4, 3, 2, 1, 2, 1, 0][..],
            ),
            (
                "direct",
                "f[x_]:=x+1",
                r#"1+f[Input["q"]]"#,
                &[("q", "2+3")][..],
                &[3, 2, 0, 2, 1, 0][..],
            ),
            (
                "guard",
                r#"f[x_ /; Input["q"]]:=x+1"#,
                r#"1+Input["p"]"#,
                &[("p", "f[3]"), ("q", "True")][..],
                &[3, 1, 3, 2, 1, 0][..],
            ),
            (
                "sub",
                "f[x_][y_]:=x+y",
                r#"1+Input["p"]"#,
                &[("p", r#"f[1][Input["q"]]"#), ("q", "2+2")][..],
                &[4, 3, 1, 3, 2, 1, 0][..],
            ),
            (
                "own",
                "x:=5",
                r#"1+Input["p"]"#,
                &[("p", "x+3")][..],
                &[3, 2, 1, 0][..],
            ),
            ("own-body", "x=3\ny:=x+1", "y", &[][..], &[2, 1, 0][..]),
            (
                "own-read",
                "x=3\ny:=x+Input[\"q\"]",
                r#"1+Input["p"]"#,
                &[("p", "y+1"), ("q", "2+3")][..],
                &[5, 6, 5, 4, 3, 2, 1, 0][..],
            ),
            (
                "own-guard",
                "x=3\ny:=(x+1)/;Input[\"p\"]",
                "1+y",
                &[("p", "True")][..],
                &[2, 3, 2, 1, 0][..],
            ),
            (
                "own-head",
                "t:=Function[# + 1]",
                "t[2]",
                &[][..],
                &[1, 1, 0][..],
            ),
            (
                "own-rebound",
                "y=g[1]\ng[k_]:=k+1",
                "1+y",
                &[][..],
                &[1, 3, 2, 1, 0][..],
            ),
            (
                "set",
                "",
                r#"1+Input["p"]"#,
                &[("p", r#"x=Input["q"]"#), ("q", "2+2")][..],
                &[4, 3, 1, 2, 1, 0][..],
            ),
            (
                "func",
                "",
                r#"1+Input["p"]"#,
                &[("p", r#"Function[#+2][Input["q"]]"#), ("q", "3+4")][..],
                &[3, 2, 2, 2, 1, 0][..],
            ),
            (
                "list",
                "",
                r#"{h[Input["p"]],1+2}"#,
                &[("p", r#"{1+2,3+Input["q"]}"#), ("q", "4+5")][..],
                &[2, 4, 3, 2, 2, 1, 0, 0, 0][..],
            ),
        ] {
            let direct = trace(false, false, true, setup, source, replies);
            assert_eq!(direct.2, depths, "queued_result {name}");
            if matches!(
                name,
                "unary" | "match" | "tag" | "deep" | "direct" | "guard" | "sub"
            ) {
                assert_eq!(
                    direct
                        .1
                        .iter()
                        .filter(|event| matches!(event, TraceEvent::RuleApplied { .. }))
                        .count(),
                    1,
                    "{name}"
                );
            }
            for host in [false, true] {
                for armed in [false, true] {
                    for queued in [true, false] {
                        let candidate = trace(host, armed, queued, setup, source, replies);
                        assert_eq!(
                            candidate, direct,
                            "{mode} {name} host={host} armed={armed} queued={queued}"
                        );
                    }
                }
            }
        }
    }
}
