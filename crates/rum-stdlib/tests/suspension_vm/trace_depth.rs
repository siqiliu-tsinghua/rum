//! Public requests, including the installed CompoundExpression handler.
use super::*;

const BODY: &str = r#"CompoundExpression[1,2,3,4,5,6,Input["p"],73]"#;

#[test]
fn traced_compound_and_nested_replies_preserve_every_branch() {
    for nested in [false, true] {
        for (head, filter) in [
            ("Trace", "_Integer,0"),
            ("TraceDetail", "_Plus"),
            ("TraceDetail", "{_Plus,_Input}"),
            ("TracePrint", "_Integer,0"),
        ] {
            let source = format!("{head}[{BODY},{filter}]");
            let mut replies = vec![("p", "1+1")];
            if nested {
                replies = vec![("p", r#"Input["q"]"#), ("q", "1+1")];
            }
            for queued in [true, false] {
                let mut s = session(true);
                assert!(s.vm_pause_handle().is_some());
                s.enable_tracing(false);
                if queued {
                    for &(_, reply) in &replies {
                        s.queue_input_response(reply);
                    }
                }
                let mut result = s.eval_request(&source);
                if !queued {
                    for &(prompt, reply) in &replies {
                        let wait = result.unwrap_err();
                        assert!(
                            matches!(&wait.error, SessionRequestError::InputRequired{request} if request.prompt==prompt),
                            "{wait:?}"
                        );
                        assert!(wait.prints.is_empty());
                        result = s.resume_eval_request_with_input(reply);
                    }
                }
                let done = result.unwrap();
                let detail = r#"Association[Rule["Step", "EvaluationPass"], Rule["Before", Hold[Plus[1, 1]]], Rule["After", Hold[2]]]"#;
                let input = |prompt| {
                    format!(
                        r#"Association[Rule["Step", "EvaluationPass"], Rule["Before", Hold[Input["{prompt}"]]], Rule["After", Hold[2]]]"#
                    )
                };
                let expected = match head {
                    "Trace" if nested => {
                        "List[List[List[Hold[2]], Hold[2]], Hold[2], Hold[73]]".into()
                    }
                    "Trace" => "List[List[Hold[2]], Hold[2], Hold[73]]".into(),
                    // A lone list returned by a nested filter collapses. A
                    // sibling Input event makes the inner depth observable.
                    "TraceDetail" if filter == "_Plus" => format!("List[List[{detail}]]"),
                    "TraceDetail" if nested => {
                        format!("List[List[List[{detail}], {}], {}]", input("q"), input("p"))
                    }
                    "TraceDetail" => format!("List[List[{detail}], {}]", input("p")),
                    _ => "73".to_owned(),
                };
                assert_eq!(
                    done.value.to_string(),
                    expected,
                    "{source} nested={nested} queued={queued}"
                );
                let prints = match (head, nested) {
                    ("TracePrint", true) => vec!["    2", "  2", "2", "73"],
                    ("TracePrint", false) => vec!["  2", "2", "73"],
                    _ => vec![],
                };
                assert_eq!(done.prints, prints);
                assert!(done.messages.is_empty());
                assert!(s.pending_input_request().is_none());
                assert!(s.eval_request("1+2").unwrap().trace.is_empty());
            }
        }
    }
}
