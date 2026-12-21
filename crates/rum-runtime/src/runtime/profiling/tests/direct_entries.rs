//! Native Session calls can start outside the VM or under another session's scope.
use super::*;
use crate::runtime::profiling::logical::{ExecutionScope, Outcome, Policy, context, segments};
use crate::runtime::test_builtins::session_with_test_control_builtins;
use std::sync::Arc;

const MODULE: &[&str] = &[
    "module.eval.total",
    "module.resume_initializers",
    "module.initializer.evaluate",
    "module.body.evaluate",
];

#[test]
fn direct_while_records_test_and_break() {
    let _enabled = test_support::enabled();
    let mut session = session_with_test_control_builtins();
    let body = session.lower_request("Break[]").unwrap().expr;
    let args = SharedArgs::from(vec![system_expr("True"), body]);
    assert_eq!(session.eval_while(&args).unwrap(), system_expr("Null"));
    snapshot("direct", "while", WHILE, &[OK, OK, ERROR, ERROR]);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_compound_continues_after_input() {
    let _enabled = test_support::enabled();
    let mut session = session_with_test_control_builtins();
    let first = session.lower_request("InputString[]").unwrap().expr;
    let args = SharedArgs::from(vec![first, Expr::small_integer(7)]);
    assert!(matches!(
        session.eval_compound_expression(&args),
        Err(EvalError::InputRequired { .. })
    ));
    snapshot("direct", "paused", COMPOUND, &[OPEN; 2]);
    assert_eq!(
        session.resume_suspended_evaluation("reply").unwrap(),
        Expr::small_integer(7)
    );
    snapshot("direct", "resumed", COMPOUND, &[OK.map(|n| n * 2); 2]);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_module_records_initializers_and_body() {
    let _enabled = test_support::enabled();
    let mut session = Session::new();
    let bindings = session.lower_request("{x=3}").unwrap().expr;
    let body = session.lower_request("x").unwrap().expr;
    assert_eq!(
        session.eval_module(&[bindings, body]).unwrap(),
        Expr::small_integer(3)
    );
    snapshot("direct", "module", MODULE, &[OK; 4]);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_module_keeps_its_root_across_initializer_resume() {
    let _enabled = test_support::enabled();
    let mut session = session_with_test_control_builtins();
    let bindings = session.lower_request("{x=InputString[],y=3}").unwrap().expr;
    let body = session.lower_request("x").unwrap().expr;
    assert!(matches!(
        session.eval_module(&[bindings, body]),
        Err(EvalError::InputRequired { .. })
    ));
    snapshot("direct", "paused", MODULE, &[OPEN, OPEN, OPEN, [0; 10]]);
    assert_eq!(
        session.resume_suspended_evaluation("reply").unwrap(),
        Expr::string("reply")
    );
    snapshot(
        "direct",
        "resumed",
        MODULE,
        &[OK, OK, OK.map(|n| n * 2), OK],
    );
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_function_records_application() {
    let _enabled = test_support::enabled();
    let mut session = session_with_test_control_builtins();
    let function = session.lower_request("Function[7]").unwrap().expr;
    assert_eq!(
        session.try_apply_function(&function, &[]).unwrap(),
        Some(Expr::small_integer(7))
    );
    snapshot("direct", "function", FUNCTION, &[OK]);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_status_projection_records_application() {
    let _enabled = test_support::enabled();
    let mut session = session_with_test_control_builtins();
    let status = session.lower_request(r#"Failure["x", <||>]"#).unwrap().expr;
    assert_eq!(
        session
            .try_apply_function(&status, &[Expr::string("Tag")])
            .unwrap(),
        Some(Expr::string("x"))
    );
    snapshot("direct", "status", FUNCTION, &[OK]);
    Session::logical_profile_test_assert_quiescent();
}

#[test]
fn direct_catch_under_another_session_owns_its_root() {
    let _enabled = test_support::enabled();
    let outer = Session::new();
    let scope = ExecutionScope::enter(&outer);
    let parent = outer.logical_phase_start("outer", Policy::Expr).unwrap();
    let mut inner = session_with_test_control_builtins();
    inner.register_vm_test_callback(BuiltinSpec::ordinary(
        "InspectCatchRoot",
        "Check the live native Catch ancestor from its evaluated body.",
        |session, _, _| {
            let path = segments::ancestry(&test_support::epoch()).unwrap();
            let mut root = path.as_ref();
            while let Some(parent) = root.parent.as_deref() {
                root = parent;
            }
            assert_eq!(
                root.key,
                AggregateKey::Runtime {
                    phase: "catch.eval.total",
                    source: None
                }
            );
            let control = session.request_interrupt_control.borrow();
            assert!(Arc::ptr_eq(&root.owner.control, &control));
            assert_eq!(root.owner.generation, control.logical_generation());
            Ok(Expr::small_integer(7))
        },
        MemoryGrowthContract::NonAmplifying,
    ));
    let body = inner.lower_request("InspectCatchRoot[]").unwrap().expr;
    assert_eq!(inner.eval_catch(&[body]).unwrap(), Expr::small_integer(7));
    assert!(Arc::ptr_eq(
        &context::execution_control().unwrap(),
        &outer.request_interrupt_control.borrow()
    ));
    parent.finish(Outcome::Ok);
    drop(scope);
    assert!(context::execution_control().is_none());
    snapshot("direct", "nested", CATCH, &[OK; 3]);
    Session::logical_profile_test_assert_quiescent();
}
