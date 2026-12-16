//! Distinguish a prepared child from raw syntax: putting the value back
//! through argument preparation would consume an escape or splice twice.
use super::*;

#[test]
fn definition_read_does_not_reenter_the_unevaluated_operand() {
    Interval {
        setup: r#"u[x_,y_]:=(Print[2];InputString["second"];<|a->1|>)"#,
        source: r#"AssociateTo[u[Unevaluated[InputString["forbidden"]],(Print[1];InputString["first"])],b->2]"#,
        answer: "<|a->1,b->2|>",
        post: "Length[DownValues[u]]",
        committed: "2",
    }.check();
}

#[test]
fn prepared_pattern_does_not_splice_an_already_selected_sequence() {
    Interval {
        setup: r#"p[x_,y_]:=(Print[2];InputString["second"];h[y])"#,
        source: r#"MatchQ[h[1],p[Sequence[(Print[1];InputString["first"]),5],_]]"#,
        answer: "True",
        post: "Length[DownValues[p]]",
        committed: "1",
    }
    .check();
}

#[test]
fn declined_guard_changes_the_next_matchers_argument_order() {
    Interval {
        setup: r#"u[y_,x_]:=0/;(Print[1];InputString["first"];Print[2];InputString["second"];SetAttributes[u,Orderless];False);u[y_,x_]:=g[x,y]/;True"#,
        source: "u[1,2]",
        answer: "g[1,2]",
        post: "Attributes[u]",
        committed: "{Orderless}",
    }.check();
}

#[test]
fn prepared_rule_uses_the_special_form_raw_slot() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let out = s.eval_request("MatchQ[Rule[1,2],Rule[1,_]]").unwrap();
        assert_eq!(out.value, Expr::system_symbol("False"));
        assert_eq!(out.messages.len(), 1);
        assert_eq!(out.messages[0].symbol, "Rule");
        assert_eq!(out.messages[0].tag, "argx");
    }
}

#[test]
fn cancelling_after_the_first_path_component_keeps_the_session_field() {
    // A definition snapshot alone would miss a partial $Path change.
    for breakpoint in [false, true] {
        for abandon in [false, true] {
            let mut s = delivery(breakpoint);
            let before = s.eval_request(r#"$Path={"prior"}"#).unwrap();
            let first = s
                .eval_request(r#"$Path={InputString["a"],InputString["b"]}"#)
                .unwrap_err();
            assert_eq!(
                first.error,
                SessionRequestError::InputRequired {
                    request: RuntimeInputRequest::new("a")
                }
            );
            let second = s.resume_eval_request_with_input("new").unwrap_err();
            assert_eq!(
                second.error,
                SessionRequestError::InputRequired {
                    request: RuntimeInputRequest::new("b")
                }
            );
            s.request_cancel_handle().cancel();
            let done = if abandon {
                s.finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap()
            } else {
                s.resume_eval_request_with_input("discarded").unwrap()
            };
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            assert_eq!(s.eval_request("$Path").unwrap().value, before.value);
        }
    }
}
