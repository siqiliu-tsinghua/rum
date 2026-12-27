//! Runtime source restore, with a tail observer of the child's typed
//! InputRequired before restore turns it into its documented terminal failure.
use super::super::descriptors::{Fixture, Variant};
use super::primary::Descriptor;
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{BuiltinSpec, HoldAttribute, MemoryGrowthContract};
use rum_runtime::{EvalError, RuntimeInputKind, RuntimeInputRequest, Session, SessionRequestError};
use std::cell::RefCell;
std::thread_local! {
    static OWNER: RefCell<Option<rum_runtime::RequestCancelHandle>> = const { RefCell::new(None) };
    static ATTEMPTS: RefCell<Vec<RuntimeInputRequest>> = const { RefCell::new(Vec::new()) };
}
fn attempt(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let output = s.evaluate(args[0].clone());
    if let Err(EvalError::InputRequired { request }) = &output {
        observed(s, request);
    }
    output
}
fn observed(s: &mut Session, request: &RuntimeInputRequest) {
    ATTEMPTS.with(|rows| rows.borrow_mut().push(request.clone()));
    OWNER.with(|owner| *owner.borrow_mut() = Some(s.request_cancel_handle()));
}
fn install_observer(s: &mut Session) {
    ATTEMPTS.with(|rows| rows.borrow_mut().clear());
    OWNER.with(|owner| *owner.borrow_mut() = None);
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "OracleRestoreAttempt",
        "Observe child input without owning continuation",
        HoldAttribute::HoldAll,
        attempt,
        MemoryGrowthContract::Delegated,
    ));
    s.test_vm_bind_oracle_witness("OracleRestoreAttempt", Some(observed));
}
fn value(s: &mut Session, source: &str, expected: &str) {
    let r = s.eval_request(source).unwrap();
    assert_eq!(r.value.to_string(), expected, "{source}");
    assert!(r.termination.is_none());
    assert!(r.messages.is_empty());
    assert!(r.prints.is_empty());
    assert!(r.trace.is_empty());
}
pub fn image(twice: bool) -> String {
    let second = if twice {
        "OracleRestoreAttempt[Input[\"restore:4\"]];"
    } else {
        ""
    };
    format!(
        r#"DefinePackage["OracleRestore`",Public[{{get}}],secret=73;get[]:=secret]
Global`prefix=11;Global`log={{}};Global`suffix=0
RestoreSealedReferences["OracleRestore`",HoldComplete[WithCleanup[WithCleanup[(AppendTo[Global`log,1];Print[1];AppendTo[Global`log,2];Print[2];OracleRestoreAttempt[InputString["restore:2"]];AppendTo[Global`log,3];Print[3];{second}Global`suffix=1;AppendTo[Global`log,5];Print[5]),(AppendTo[Global`log,90])],(AppendTo[Global`log,91])]]]
Global`after=99"#
    )
}
fn source_session() -> Session {
    let mut s = super::super::support::session::new();
    // Discard the oracle's seed. Only the image may supply this log.
    let cleared = s
        .eval_request("ClearAll[Global`log,Global`probe];ValueQ[Global`log]")
        .unwrap();
    assert_eq!(cleared.value, Expr::system_symbol("False"));
    assert!(cleared.termination.is_none() && cleared.messages.is_empty());
    assert!(cleared.prints.is_empty() && cleared.trace.is_empty());
    let providers = crate::HostConfig::default();
    s.apply_config(providers.runtime_config());
    s.set_file_io(providers.file_io);
    s.set_entropy_source(providers.entropy_source);
    assert!(s.vm_pause_handle().is_some());
    install_observer(&mut s);
    s
}

fn assert_retirement(twice: bool, queue_first: bool) {
    let mut s = source_session();
    value(&mut s, "Global`old=9", "9");
    let old = s.request_cancel_handle();
    s = source_session();
    if queue_first {
        s.queue_input_response("first");
    }
    let failure = s
        .restore_snapshot_request(&image(twice))
        .expect_err("restore must retire input");
    let (expected, prints, log): (_, &[_], _) = if queue_first {
        (
            RuntimeInputRequest::new("restore:4").input(),
            &["1", "2", "3"],
            "List[1, 2, 3, 90, 91]",
        )
    } else {
        (
            RuntimeInputRequest {
                kind: RuntimeInputKind::InputString,
                prompt: "restore:2".into(),
                password: false,
            },
            &["1", "2"],
            "List[1, 2, 90, 91]",
        )
    };
    ATTEMPTS.with(|rows| {
        assert_eq!(
            *rows.borrow(),
            vec![expected.clone()],
            "actual child InputRequired; no second request"
        )
    });
    assert_eq!(
        failure.error,
        SessionRequestError::Other {
            message: "snapshot restore unexpectedly requested input".into()
        }
    );
    assert_eq!(failure.prints, prints);
    assert!(failure.messages.is_empty(), "{failure:?}");
    assert!(failure.trace.is_empty());
    assert!(s.pending_input_request().is_none());
    assert_eq!(
        s.resume_eval_request_with_input("unused")
            .unwrap_err()
            .error,
        SessionRequestError::Other {
            message: "no suspended evaluation is waiting for host input".into()
        }
    );
    value(
        &mut s,
        "{Global`prefix,Global`log,Global`suffix,ValueQ[Global`after],ValueQ[Global`old],OracleRestore`get[]}",
        &format!("List[11, {log}, 0, False, False, 73]"),
    );
    value(&mut s, "1+1", "2");
    // Retired request identity cannot cancel the next accepted request.
    let fresh = RuntimeInputRequest::new("fresh restore");
    let waiting = s
        .eval_request("InputString[\"fresh restore\"]")
        .unwrap_err();
    assert_eq!(s.pending_input_request(), Some(&fresh));
    assert_eq!(
        waiting.error,
        SessionRequestError::InputRequired { request: fresh }
    );
    old.cancel();
    OWNER.with(|owner| {
        owner
            .borrow()
            .as_ref()
            .expect("restore owner observed at child input")
            .cancel()
    });
    let r = s.resume_eval_request_with_input("fresh").unwrap();
    assert_eq!(r.value, Expr::string("fresh"));
    assert!(r.termination.is_none());
    assert!(r.messages.is_empty() && r.prints.is_empty() && r.trace.is_empty());
    value(&mut s, "Global`log", log);
    ATTEMPTS.with(|rows| assert_eq!(*rows.borrow(), vec![expected]));
    if queue_first {
        println!(
            "RESTORE_BOUNDARY queued_first=true child=Input prompt=restore:4 prints=1,2,3 cleanup=inner,outer pending=none resume=rejected fresh=PASS"
        );
    } else {
        println!(
            "RESTORE_BOUNDARY retired_twice={twice} child=InputString prompt=restore:2 cleanup=inner,outer pending=none resume=rejected fresh=PASS"
        );
    }
}
fn restore(caller: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    assert!(caller.vm_pause_handle().is_some());
    assert_retirement(args[0].to_string() == "2", false);
    Ok(Expr::small_integer(73))
}

#[test]
fn source_restore_retires_the_second_child_after_a_queued_first_answer() {
    assert_retirement(true, true);
}

fn configure(s: &mut Session) {
    s.register_builtin(BuiltinSpec::ordinary(
        "OracleRestoreBoundary",
        "Drive public restore boundary",
        restore,
        MemoryGrowthContract::Delegated,
    ));
    s.test_vm_bind_oracle_witness("OracleRestoreBoundary", None);
}
pub fn fixture(entry: &str, v: Variant) -> Fixture {
    let mut f = Fixture::new(
        entry,
        if v == Variant::Twice {
            "OracleRestoreBoundary[2]"
        } else {
            "OracleRestoreBoundary[1]"
        },
    );
    f.configure = configure;
    f.expected_value = Some("73".into());
    f.expected_log = Some("List[]".into());
    f.expected_prints = Some(vec![]);
    f.expected_messages = Some(vec![]);
    f.pause_prints = Some(vec![]);
    f.pause_messages = Some(vec![]);
    f.pause_trace = Some(vec![]);
    f
}
pub fn descriptor() -> Descriptor {
    Descriptor {
        id: "RestoreSealedReferences.body",
        entry: "RestoreSealedReferences.body",
        factory: fixture,
        variants: &[Variant::Middle, Variant::Twice],
        boundary: true,
        lifecycle: |_| 0,
    }
}

#[test]
fn resumed_caller_enters_public_restore_and_retires_its_child() {
    super::boundaries::paired_caller(fixture("RestoreSealedReferences.body", Variant::Twice));
}
