use super::core_session;
use rum_runtime::SessionRequestError;

fn resumed(source: &str, answers: &[(&str, &str)], expected: &str, prints: &[&str]) {
    let mut s = core_session();
    let mut result = s.eval_request(source);
    for &(prompt, answer) in answers {
        let failure = result.expect_err("missing suspension");
        let SessionRequestError::InputRequired { request } = failure.error else {
            panic!("expected input, got {:?}", failure.error);
        };
        assert_eq!(request.prompt, prompt, "{source}");
        result = s.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(done.prints, prints, "{source}");
    assert!(done.messages.is_empty(), "{source}");
    assert_eq!(done.value.to_string(), expected, "{source}");

    let mut fresh = core_session();
    for &(_, answer) in answers {
        fresh.queue_input_response(answer);
    }
    let ready = fresh.eval_request(source).unwrap();
    assert_eq!(ready.value, done.value);
    assert_eq!(ready.prints, done.prints);
    assert_eq!(ready.messages, done.messages);
}

#[test]
fn selector_immediate_rhs_guard_and_inserted_rhs_resume_once() {
    resumed(
        r#"a=<|"k"->1,"j"->2|>;b=a;
           {ReplacePart[a,{
              (Print["position"];InputString["index"];1)->(Print["rhs"];InputString["value"]),
              Key[InputString["key"]]:>((Print["selected"];InputString["new"])/;
                (Print["guard"];MatchQ[InputString["accept"],"yes"]))}],b}"#,
        &[
            ("index", "1"),
            ("value", "old"),
            ("key", "k"),
            ("accept", "yes"),
            ("new", "nine"),
        ],
        r#"List[Association[Rule["k", "nine"], Rule["j", 2]], Association[Rule["k", 1], Rule["j", 2]]]"#,
        &["position", "rhs", "guard", "selected"],
    );
}

#[test]
fn pattern_then_reverse_guards_resume_with_one_shared_claim() {
    resumed(
        r#"probe[v_] := (Print[v];MatchQ[InputString["candidate"],"yes"]);
           ReplacePart[<|x->1,y->2|>,{
             Key[x]:>(fallback/;(Print["earlier"];True)),
             Key[y]:>(second/;(Print["fallback"];True)),
             {i_?probe}:>(winner[i]/;(Print[i];MatchQ[InputString["guard"],"yes"]))}]"#,
        &[
            ("candidate", "yes"),
            ("candidate", "yes"),
            ("guard", "no"),
            ("guard", "yes"),
        ],
        "Association[Rule[x, winner[1]], Rule[y, second]]",
        &["1", "2", "2", "1", "fallback"],
    );
}
