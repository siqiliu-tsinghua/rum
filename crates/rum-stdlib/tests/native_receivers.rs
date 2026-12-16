//! Rust callers can dispatch a prepared definition, control operation or
//! rewrite both on entry and after the host resumes a previous child.
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{
    ControlDataBuiltin, MemoryGrowthContract, PreparedDefinitionLhs,
    PreparedDefinitionLhsContinuation, RewriteDataBuiltin,
};
use rum_runtime::{BuiltinSpec, EvalError, RuntimeInputRequest, Session, SessionRequestError};

fn dispatch(s: &mut Session, call: &Expr) -> Result<Expr, EvalError> {
    let Expr::Call { head, args } = call else {
        panic!("expected held call")
    };
    match head.to_string().as_str() {
        "If" => s.eval_control_data_builtin(ControlDataBuiltin::If, head, args),
        "MatchQ" => s.eval_rewrite_data_builtin(RewriteDataBuiltin::MatchQ, head, args),
        "ReplaceList" => s.eval_rewrite_data_builtin(RewriteDataBuiltin::ReplaceList, head, args),
        "Fold" => {
            let handler = s
                .registered_builtin_specs()
                .find(|spec| spec.name == "Fold")
                .unwrap()
                .handler
                .unwrap();
            handler(s, head, args)
        }
        "f" => s.prepare_definition_lhs_for_consumer(
            call.clone(),
            PreparedDefinitionLhsContinuation::new(finish_lhs, args.clone()),
        ),
        other => panic!("unexpected operation {other}"),
    }
}

fn finish_lhs(
    s: &mut Session,
    lhs: PreparedDefinitionLhs,
    _: SharedArgs,
) -> Result<Expr, EvalError> {
    s.evaluate_prepared_definition_lhs(&lhs)
}

fn after_input(
    s: &mut Session,
    _: PreparedDefinitionLhs,
    args: SharedArgs,
) -> Result<Expr, EvalError> {
    dispatch(s, &args[0])
}

fn enter(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    if args.len() == 1 {
        return dispatch(s, &args[0]);
    }
    // For the second inlet, leave the native call before dispatching the
    // retained operation. Only the public preparation callback gets it back.
    s.prepare_definition_lhs_for_consumer(
        args[1].clone(),
        PreparedDefinitionLhsContinuation::new(after_input, args.clone()),
    )
}

fn session() -> Session {
    let mut s = Session::new();
    rum_stdlib::install_core(&mut s);
    let mut spec = BuiltinSpec::ordinary(
        "ReceiveCall",
        "receiver test",
        enter,
        MemoryGrowthContract::Delegated,
    );
    spec.attributes = s
        .registered_builtin_specs()
        .find(|spec| spec.name == "HoldComplete")
        .unwrap()
        .attributes;
    s.register_builtin(spec);
    s.eval_request(
        r#"ticks=0;tail=0; gate[_]:=(ticks++;InputString["b"];True);
        f[x_]:=(ticks++;InputString["b"];x+1)"#,
    )
    .unwrap();
    s
}

fn exercise(call: &str, answer: &str) {
    for (suffix, prompts) in [
        ("", &["a", "b"][..]),
        (
            r#",prepare[InputString["enter"]]"#,
            &["enter", "a", "b"][..],
        ),
    ] {
        let program = format!("result=ReceiveCall[{call}{suffix}];tail=1;result");
        for stop in 0..=prompts.len() {
            let mut s = session();
            let mut output = s.eval_request(&program);
            for (index, &prompt) in prompts.iter().enumerate() {
                let wait = output.as_ref().unwrap_err();
                assert_eq!(
                    wait.error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new(prompt),
                    },
                    "{program} at {index}"
                );
                if index == stop {
                    s.request_cancel_handle().cancel();
                    let report = s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        report.termination,
                        Some(rum_runtime::EvalTerminationReason::Cancelled)
                    );
                    assert_eq!(
                        report.value,
                        s.lower_text(r#"TerminatedEvaluation["Cancelled"]"#)
                            .unwrap()
                    );
                    assert!(report.prints.is_empty());
                    assert_eq!(report.messages.len(), 1);
                    let m = &report.messages[0];
                    assert_eq!(
                        (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
                        ("General", "cancel", "evaluation cancelled by host")
                    );
                    break;
                }
                output = s.resume_eval_request_with_input("yes");
            }
            assert!(s.pending_input_request().is_none());
            let (ticks, tail) = if stop == prompts.len() {
                let report = output.unwrap();
                assert_eq!(report.value, s.lower_text(answer).unwrap(), "{program}");
                assert!(report.messages.is_empty() && report.prints.is_empty());
                (2, 1)
            } else {
                (stop + 3 - prompts.len(), 0)
            };
            assert_eq!(
                s.eval_request("{ticks,tail}").unwrap().value,
                s.lower_text(&format!("{{{ticks},{tail}}}")).unwrap(),
                "{program}"
            );
        }
    }
}

#[test]
fn prepared_lhs_keeps_the_completed_argument_and_dispatches_once() {
    exercise(r#"f[(ticks++;InputString["a"];6)]"#, "7");
}

#[test]
fn control_and_rewrite_receivers_keep_the_branch_and_binding_across_input() {
    exercise(
        r#"If[(ticks++;InputString["a"];True),(ticks++;InputString["b"];7),99]"#,
        "7",
    );
    exercise(r#"MatchQ[(ticks++;InputString["a"];6),_?gate]"#, "True");
    exercise(
        r#"ReplaceList[(ticks++;InputString["a"];6), x_Integer :> (ticks++;InputString["b"];x+1)]"#,
        "{7}",
    );
}

#[test]
fn saved_feedback_resumes_twice_from_a_rust_continuation() {
    exercise(
        r#"Fold[Function[{x,y},(ticks++;InputString[If[y==1,"a","b"]];x+y)],0,{1,2}]"#,
        "3",
    );
}

#[test]
fn declined_prepared_call_restores_unevaluated_wrappers_at_the_original_positions() {
    // The prepared dispatch declines. The residual then gets its own VM
    // fixed-point pass, so the guard runs twice but the middle argument once.
    let waits = [("enter", 0), ("arg", 1), ("guard", 2), ("guard", 3)];
    for (suffix, prompts) in [
        ("", &waits[1..]),
        (r#",prepare[InputString["enter"]]"#, &waits[..]),
    ] {
        for stop in 0..=prompts.len() {
            let mut s = session();
            s.eval_request(
                r#"Clear[f]; keep:=(ticks+=100;99); other:=(ticks+=200;100);
                   f[x_,y_,z_]/;(ticks++;InputString["guard"];False):=42"#,
            )
            .unwrap();
            let args = r#"Unevaluated[keep],(ticks++;InputString["arg"];6),Unevaluated[other]"#;
            let mut result = s.eval_request(&format!("ReceiveCall[f[{args}]{suffix}]"));
            for (index, &(prompt, _)) in prompts.iter().enumerate() {
                assert_eq!(
                    result.as_ref().unwrap_err().error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new(prompt)
                    }
                );
                if stop == index {
                    s.request_cancel_handle().cancel();
                    let cancelled = s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        cancelled.termination,
                        Some(rum_runtime::EvalTerminationReason::Cancelled)
                    );
                    break;
                }
                result = s.resume_eval_request_with_input("yes");
            }
            if stop == prompts.len() {
                let done = result.unwrap();
                assert!(done.messages.is_empty() && done.prints.is_empty());
                assert_eq!(
                    done.value,
                    s.lower_text("f[Unevaluated[keep],6,Unevaluated[other]]")
                        .unwrap()
                );
            }
            assert!(s.pending_input_request().is_none());
            let ticks = prompts.get(stop).map_or(3, |&(_, n)| n);
            assert_eq!(
                s.eval_request("ticks").unwrap().value,
                Expr::small_integer(ticks)
            );
        }
    }
}
