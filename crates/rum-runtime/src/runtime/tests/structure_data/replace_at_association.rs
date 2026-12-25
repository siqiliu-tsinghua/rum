//! Call the native path driver directly as well as the ordinary VM request.
use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
mod storage;

fn native(s: &mut Session, source: &str) -> Result<Expr, EvalError> {
    let Expr::Call { head, args } = s.lower_text(source).unwrap() else {
        panic!("expected ReplaceAt call");
    };
    s.eval_replace_at(&head, &args)
}

#[test]
fn native_and_vm_match_values_and_rebuild_the_same_rules() {
    let _entry = NativeStackEntry::enter();
    for (args, expected) in [
        ("_->9, 1", "Association[Rule[x, 9], RuleDelayed[y, 3]]"),
        (
            "n_Integer:>f[n], -1",
            "Association[Rule[x, List[1, 2]], RuleDelayed[y, f[3]]]",
        ),
        (
            "_->9, {1,-1}",
            "Association[Rule[x, List[1, 9]], RuleDelayed[y, 3]]",
        ),
        (
            "_->9, {System`Key[x],2}",
            "Association[Rule[x, List[1, 9]], RuleDelayed[y, 3]]",
        ),
        (
            "_Rule->bad, All",
            "Association[Rule[x, List[1, 2]], RuleDelayed[y, 3]]",
        ),
        (
            "_->9, Span[2,1,-1]",
            "Association[Rule[x, 9], RuleDelayed[y, 9]]",
        ),
        (
            "{3->4,4->5}, {{-1},{System`Key[y]}}",
            "Association[Rule[x, List[1, 2]], RuleDelayed[y, 5]]",
        ),
    ] {
        let source = format!("ReplaceAt[<|x->{{1,2}},y:>3|>,{args}]");
        let mut s = session_with_test_control_builtins();
        let direct = native(&mut s, &source).unwrap();
        assert_eq!(
            direct.to_string(),
            expected,
            "native value ownership for {source}"
        );
        let vm = s.eval_request(&source).unwrap();
        assert!(vm.messages.is_empty(), "{source}");
        assert_eq!(direct, vm.value, "{source}");
    }
}

#[test]
fn native_and_vm_resume_setup_and_repeated_guards_in_order() {
    let _entry = NativeStackEntry::enter();
    let source = r#"ReplaceAt[(InputString["target"];<|a->1,b:>2|>),
        (InputString["rule"];{n_Integer:>(hit[n]/;MatchQ[InputString["guard"],"yes"]),2->3}),
        (InputString["pos"];{{-1},{System`Key[b]},{1}})]"#;
    let answers = [
        ("target", ""),
        ("pos", ""),
        ("rule", ""),
        ("guard", "no"),
        ("guard", "yes"),
        ("guard", "yes"),
    ];
    let mut s = session_with_test_control_builtins();
    let mut result = native(&mut s, source);
    for (prompt, answer) in answers {
        assert!(
            matches!(&result, Err(EvalError::InputRequired { request }) if request.prompt == prompt),
            "native {prompt}: {result:?}"
        );
        result = s.resume_suspended_evaluation(answer);
    }
    let direct = result.unwrap();
    assert_eq!(
        direct.to_string(),
        "Association[Rule[a, hit[1]], RuleDelayed[b, hit[3]]]",
        "resumed values"
    );
    assert!(s.pending_input_request().is_none());

    let mut vm = session_with_test_control_builtins();
    vm.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = vm.eval_request(source);
    for (prompt, answer) in answers {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new(prompt),
            }
        );
        vm.assert_maintained_memory_accounting();
        result = vm.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(done.value, direct);
    assert!(done.messages.is_empty());
    assert_eq!(vm.engine.active_bytes(), 0);
    vm.assert_maintained_memory_accounting();
}

#[test]
fn delayed_rhs_is_inserted_before_unheld_input_resumes() {
    let _entry = NativeStackEntry::enter();
    let source = r#"ReplaceAt[<|a->1,b:>2|>, n_Integer:>h[n,InputString["value"]], All]"#;
    let mut s = session_with_test_control_builtins();
    let raw = native(&mut s, source).unwrap();
    assert_eq!(
        raw.to_string(),
        r#"Association[Rule[a, h[1, InputString["value"]]], RuleDelayed[b, h[2, InputString["value"]]]]"#
    );
    assert!(
        matches!(s.evaluate(raw), Err(EvalError::InputRequired { request }) if request.prompt == "value")
    );
    let direct = s.resume_suspended_evaluation("new").unwrap();
    assert_eq!(
        direct.to_string(),
        r#"Association[Rule[a, h[1, "new"]], RuleDelayed[b, h[2, InputString["value"]]]]"#
    );
    assert!(s.pending_input_request().is_none());
    let mut vm = session_with_test_control_builtins();
    assert_eq!(
        vm.eval_request(source).unwrap_err().error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("value"),
        }
    );
    let done = vm.resume_eval_request_with_input("new").unwrap();
    assert!(done.messages.is_empty());
    assert_eq!(done.value, direct);
}
