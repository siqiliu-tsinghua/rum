//! Exercise both native continuations and prepared VM work. An eval_request
//! alone does not exercise the frozen rule, candidate, and guard lists.
use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
mod storage;

fn native(s: &mut Session, source: &str) -> Result<Expr, EvalError> {
    let Expr::Call { head, args } = s.lower_text(source).unwrap() else {
        panic!("expected ReplacePart call");
    };
    s.eval_replace_part(&head, &args)
}

#[test]
fn native_and_vm_replace_the_same_association_values() {
    let _entry = NativeStackEntry::enter();
    for (rules, expected) in [
        (
            "{1,2}->9",
            "Association[Rule[x, List[1, 9]], RuleDelayed[y, 3]]",
        ),
        (
            "{System`Key[x],2}->9",
            "Association[Rule[x, List[1, 9]], RuleDelayed[y, 3]]",
        ),
        (
            "{1,2}:>(9/;True)",
            "Association[Rule[x, List[1, 9]], RuleDelayed[y, 3]]",
        ),
        (
            "Span[All]:>(9/;True)",
            "Association[Rule[x, 9], Rule[y, 9]]",
        ),
        (
            "{i_,j_}:>p[i,j]",
            "Association[Rule[x, List[p[1, 1], p[1, 2]]], RuleDelayed[y, 3]]",
        ),
        (
            "{1:>(8/;True),System`Key[x]:>(9/;True)}",
            "Association[Rule[x, 9], RuleDelayed[y, 3]]",
        ),
        (
            "{System`Key[y]->9,2:>(8/;False)}",
            "Association[Rule[x, List[1, 2]], Rule[y, 9]]",
        ),
    ] {
        let source = format!("ReplacePart[<|x->{{1,2}},y:>3|>,{rules}]");
        let mut s = session_with_test_control_builtins();
        let direct = native(&mut s, &source).unwrap();
        assert_eq!(direct.to_string(), expected, "{source}");
        let vm = s.eval_request(&source).unwrap();
        assert!(vm.messages.is_empty());
        assert_eq!(vm.value, direct, "{source}");
    }
}

fn resume_native(source: &str, answers: &[(&str, &str)], expected: &str) {
    let _entry = NativeStackEntry::enter();
    let mut s = session_with_test_control_builtins();
    s.eval_text(r#"probe[v_] := MatchQ[InputString["candidate"],"yes"]"#)
        .unwrap();
    let mut result = native(&mut s, source);
    for &(prompt, answer) in answers {
        assert!(
            matches!(&result, Err(EvalError::InputRequired { request }) if request.prompt == prompt),
            "{prompt}: {result:?}"
        );
        result = s.resume_suspended_evaluation(answer);
    }
    assert_eq!(result.unwrap().to_string(), expected, "frozen targets");
    assert!(s.pending_input_request().is_none());
}

#[test]
fn native_frozen_candidates_keep_value_positions_across_rules() {
    resume_native(
        "ReplacePart[<|x->1,y->2|>,{1->3,{{System`Key[x]},{i_?probe}}:>p[i],{2,1}->9}]",
        &[("candidate", "no"), ("candidate", "yes")],
        "Association[Rule[x, p[i]], Rule[y, p[9]]]",
    );
}

#[test]
fn native_frozen_guards_keep_keyed_claims_across_pauses() {
    resume_native(
        r#"ReplacePart[<|x->1,y->2|>,{
             System`Key[x]:>(wrong/;MatchQ[InputString["claimed"],"yes"]),
             {i_?probe}:>(p[i]/;MatchQ[InputString["guard"],"yes"]),
             System`Key[y]:>(9/;MatchQ[InputString["key"],"yes"])}]"#,
        &[
            ("candidate", "yes"),
            ("candidate", "yes"),
            ("key", "yes"),
            ("guard", "yes"),
        ],
        "Association[Rule[x, p[1]], Rule[y, 9]]",
    );
}

#[test]
fn vm_resuming_contested_paths_accounts_for_pending_storage() {
    let mut s = session_with_test_control_builtins();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = s.eval_request(
        r#"ReplacePart[<|x->1,y->2|>,{
            Span[All]:>(8/;MatchQ[InputString["earlier"],"yes"]),
            System`Key[x]:>(9/;MatchQ[InputString["key"],"yes"])}]"#,
    );
    for prompt in ["key", "earlier"] {
        let error = result.unwrap_err().error;
        assert_eq!(
            error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new(prompt),
            }
        );
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input("yes");
    }
    assert_eq!(
        result.unwrap().value.to_string(),
        "Association[Rule[x, 9], Rule[y, 8]]"
    );
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}
