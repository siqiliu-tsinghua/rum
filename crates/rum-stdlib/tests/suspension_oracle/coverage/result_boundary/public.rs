//! Exercise the same host interfaces on both native owners. Each denial has
//! a successful control with the same callback or guest source.
use super::{
    COMPOUND,
    routes::{clean, installed},
};
use rum_core::{Expr, SharedArgs};
use rum_runtime::{
    BuiltinFn, BuiltinSpec, EvalError, EvalTerminationReason, RuntimeInputRequest, Session,
    SessionRequestError, kernel_api::MemoryGrowthContract,
};

fn armed(name: &str) -> Session {
    let mut s = installed(name);
    if name == COMPOUND {
        let mut limits = s.resource_limits();
        limits.eval_memory_limit = Some(1_000_000_000);
        s.set_resource_limits(limits);
    }
    s
}

fn reuse(s: &mut Session, name: &str) {
    if name == COMPOUND {
        let stats = s.accounting_shadow().unwrap().snapshot();
        assert!(stats.callbacks > 0 && stats.live == 0 && stats.pushes == stats.pops);
    }
    clean(s);
}

fn child(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let expr = s.lower_text(r#"InputString["child"]"#).unwrap();
    s.evaluate(expr)
}

fn wrong_prompt(s: &mut Session, head: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let actual = child(s, head, args).unwrap_err();
    assert!(matches!(actual,EvalError::InputRequired{request}
        if request == RuntimeInputRequest::new("child")));
    assert_eq!(
        s.pending_input_request(),
        Some(&RuntimeInputRequest::new("child"))
    );
    Err(EvalError::InputRequired {
        request: RuntimeInputRequest::new("forged"),
    })
}

#[test]
fn native_return_requires_the_actual_parked_prompt() {
    for name in [COMPOUND, "Fold"] {
        let call = if name == COMPOUND {
            "CompoundExpression[Ask[],42]"
        } else {
            "Saved[Function[{a,b},Ask[]],0,{1}]"
        };
        for after in [false, true] {
            for tamper in [false, true] {
                let mut s = armed(name);
                let handler: BuiltinFn = if tamper { wrong_prompt } else { child };
                s.register_builtin(BuiltinSpec::ordinary(
                    "Ask",
                    "test child",
                    handler,
                    MemoryGrowthContract::Incremental,
                ));
                let first = if after {
                    r#"InputString["first"]"#
                } else {
                    "1"
                };
                let mut result = s.eval_request(&format!(
                    r#"tail=0;{first};v={call};tail=1;Print["done"];v"#
                ));
                if after {
                    assert_eq!(
                        result.unwrap_err().error,
                        SessionRequestError::InputRequired {
                            request: RuntimeInputRequest::new("first")
                        }
                    );
                    result = s.resume_eval_request_with_input("one");
                }
                let wait = result.unwrap_err();
                assert!(wait.prints.is_empty() && wait.messages.is_empty());
                if tamper {
                    assert_eq!(
                        wait.error,
                        SessionRequestError::Other {
                            message: "suspension VM: invalid native input slot".into()
                        }
                    );
                    assert!(s.pending_input_request().is_none() && !s.vm_paused());
                    assert!(s.resume_eval_request_with_input("late").is_err());
                    assert_eq!(
                        s.eval_request("tail").unwrap().value,
                        Expr::small_integer(0)
                    );
                } else {
                    let request = RuntimeInputRequest::new("child");
                    assert_eq!(s.pending_input_request(), Some(&request));
                    assert_eq!(wait.error, SessionRequestError::InputRequired { request });
                    let done = s.resume_eval_request_with_input("42").unwrap();
                    let expected = if name == COMPOUND { "42" } else { r#""42""# };
                    assert_eq!(done.value, s.lower_text(expected).unwrap());
                    assert_eq!(done.prints, ["done"]);
                    assert_eq!(
                        s.eval_request("tail").unwrap().value,
                        Expr::small_integer(1)
                    );
                }
                reuse(&mut s, name);
                println!("E2 public {name} after={after} forged prompt={tamper} PASS");
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Policy {
    Success,
    Batch,
    Restore,
}

#[test]
fn nonresumable_batch_and_failed_restore_retire_the_right_owner() {
    for (name, call) in [
        (
            COMPOUND,
            r#"CompoundExpression[InputString["one"],InputString["two"],42]"#,
        ),
        (
            "Fold",
            r#"Saved[Function[{a,b},(If[b==1,InputString["one"],InputString["two"]];a+b)],0,{1,41}]"#,
        ),
    ] {
        let source = format!("tail=0\nv={call}\ntail=1\nv");
        for mode in [Policy::Success, Policy::Batch, Policy::Restore] {
            let mut s = armed(name);
            s.queue_input_response("a");
            match mode {
                Policy::Success => {
                    s.queue_input_response("b");
                    assert_eq!(
                        s.eval_script_request(&source).unwrap().value,
                        Expr::small_integer(42)
                    );
                }
                Policy::Batch => {
                    let request = RuntimeInputRequest::new("two");
                    assert_eq!(
                        s.eval_script_request(&source).unwrap_err().error,
                        SessionRequestError::InputRequired {
                            request: request.clone()
                        }
                    );
                    assert!(matches!(
                        s.resume_eval_request_with_input("wrong").unwrap_err().error,
                        SessionRequestError::Other { .. }
                    ));
                    assert!(matches!(
                        s.restore_snapshot_request("tail=9").unwrap_err().error,
                        SessionRequestError::Other { .. }
                    ));
                    assert_eq!(s.pending_input_request(), Some(&request));
                    s.request_cancel_handle().cancel();
                    let done = s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                    assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
                }
                Policy::Restore => {
                    assert_eq!(
                        s.restore_snapshot_request(&source).unwrap_err().error,
                        SessionRequestError::Other {
                            message: "snapshot restore unexpectedly requested input".into()
                        }
                    );
                }
            }
            reuse(&mut s, name);
            let tail = if matches!(mode, Policy::Success) {
                1
            } else {
                0
            };
            assert_eq!(
                s.eval_request("tail").unwrap().value,
                Expr::small_integer(tail)
            );
            println!("E2 public {name} {mode:?} tail={tail} clean PASS");
        }
    }
}
