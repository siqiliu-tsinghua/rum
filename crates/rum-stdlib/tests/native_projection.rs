//! The memory-growth checker follows the VM's direct native return.
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{
    AbandonmentContext, BuiltinSpec, FrameAbandon, FrameAbandonAction, FrameAction, FrameRootTrace,
    FrameRootVisitor, MemoryGrowthContract, PureFrameAbandon, SuspensionFrame,
};
use rum_runtime::{EvalError, Session, SessionRequestError};
use std::sync::Arc;

fn session() -> Session {
    let mut s = Session::new();
    rum_stdlib::install_core(&mut s);
    s
}

fn wait(s: &mut Session, source: &str) {
    let err = s.eval_request(source).unwrap_err().error;
    let SessionRequestError::InputRequired { request } = err else {
        panic!("{err:?}")
    };
    assert_eq!(request.prompt, "option");
}

fn check_option_projection(name: &str, option: &str, args: &str, marker: &str) {
    let mut reference = session();
    let expected = reference
        .eval_request(&format!(r#"{name}[{args},"{option}"->True]"#))
        .unwrap()
        .value;
    assert!(expected.to_string().contains(marker));

    for cancel in [true, false] {
        let mut s = session();
        s.eval_request(&format!(
            r#"ticks=0;Unprotect[{name}];SetOptions[{name},"{option}":>(ticks+=1;Input["option"];ticks+=1;True)]"#
        )).unwrap();
        let spec = *s
            .registered_builtin_specs()
            .find(|spec| spec.name == name)
            .unwrap();
        assert_eq!(spec.memory_growth, MemoryGrowthContract::Preflight);
        let replacement = BuiltinSpec::ordinary(
            spec.name,
            "Saved parser",
            spec.handler.unwrap(),
            spec.memory_growth,
        );
        s.register_builtin(BuiltinSpec {
            attributes: spec.attributes,
            capability: spec.capability,
            messages: spec.messages,
            ..replacement
        });
        wait(&mut s, &format!("{name}[{args}]"));
        if cancel {
            s.request_cancel_handle().cancel();
            s.finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
        } else {
            let actual = s.resume_eval_request_with_input("1").unwrap().value;
            assert_eq!(actual, expected);
        }
        assert!(s.pending_input_request().is_none());
        assert_eq!(
            s.eval_request("ticks").unwrap().value,
            Expr::small_integer(if cancel { 1 } else { 2 })
        );
    }
}

#[test]
fn rebound_parse_args_projects_after_its_delayed_option() {
    check_option_projection(
        "ParseArgs",
        "ShortOptions",
        r#"{"-ab","--color=red","--loud","file","tail"}"#,
        "color",
    );
}

#[test]
fn rebound_url_parse_projects_after_its_delayed_option() {
    check_option_projection(
        "UrlParse",
        "DecodeQuery",
        r#""https://example.test:443/a?x=a+b#f""#,
        "example.test",
    );
}

#[derive(FrameRootTrace, PureFrameAbandon)]
struct AfterOption {
    nested: bool,
}
impl SuspensionFrame for AfterOption {
    fn resume(self: Arc<Self>, s: &mut Session, result: Result<Expr, EvalError>) -> FrameAction {
        FrameAction::complete(result.and_then(|_| {
            if self.nested {
                s.evaluate(Expr::call(Expr::system_symbol("ChildProjection"), vec![]))?;
            } else {
                s.enforce_active_memory_limit_for_projected_bytes(4096)?;
            }
            Ok(Expr::string("x".repeat(4096)))
        }))
    }
}

fn projected_parent(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let input = Expr::call(
        Expr::system_symbol("InputString"),
        vec![Expr::string("option")],
    );
    let result = s.evaluate(input);
    if matches!(result, Err(EvalError::InputRequired { .. })) {
        s.insert_suspension_frame(AfterOption {
            nested: !args.is_empty(),
        });
    }
    result
}

fn resume_parent(source: &str) -> Expr {
    let mut s = session();
    s.register_builtin(BuiltinSpec::ordinary(
        "ChildProjection",
        "Child only",
        |s, _, _| {
            s.enforce_active_memory_limit_for_projected_bytes(4096)?;
            Ok(Expr::small_integer(1))
        },
        MemoryGrowthContract::Preflight,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "GuardedParent",
        "Resumed native projection",
        projected_parent,
        MemoryGrowthContract::Preflight,
    ));
    wait(&mut s, source);
    s.resume_eval_request_with_input("answer").unwrap().value
}

#[test]
fn resumed_native_can_project_for_its_own_return() {
    assert_eq!(
        resume_parent("GuardedParent[]"),
        Expr::string("x".repeat(4096))
    );
}
#[test]
#[should_panic(expected = "builtin GuardedParent declared Preflight")]
fn resumed_native_cannot_borrow_its_guest_child_projection() {
    let _ = resume_parent("GuardedParent[1]");
}
