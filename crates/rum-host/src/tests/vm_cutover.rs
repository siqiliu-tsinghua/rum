use super::common::successful_eval;
use crate::{HostConfig, HostEvalOutcome, HostSession, HostVmOutcome};
use rum_runtime::{
    RuntimeInputRequest, Session, SessionConfig, SessionEvalResponse, SessionRequestError,
};
const INPUT: &str = r#"{InputString["line"],6*7}"#;

fn answer(s: &mut Session) -> SessionEvalResponse {
    assert_eq!(
        s.pending_input_request(),
        Some(&RuntimeInputRequest::new("line"))
    );
    assert!(s.resume_paused_vm_request(true).is_err());
    assert_eq!(
        s.pending_input_request(),
        Some(&RuntimeInputRequest::new("line"))
    );
    let done = s.resume_eval_request_with_input("reply").unwrap();
    assert!(done.termination.is_none() && done.messages.is_empty());
    assert_eq!(done.value.to_string(), r#"List["reply", 42]"#);
    assert!(s.pending_input_request().is_none() && !s.vm_paused());
    done
}

fn pause_then_input(s: &mut Session, constructor: &str) -> SessionEvalResponse {
    let handle = s
        .vm_pause_handle()
        .unwrap_or_else(|| panic!("{constructor} must select the VM"));
    handle.request_pause();
    assert_eq!(
        s.eval_request(INPUT).unwrap_err().error,
        SessionRequestError::Paused
    );
    assert!(s.vm_paused() && s.pending_input_request().is_none());
    assert!(s.resume_eval_request_with_input("wrong channel").is_err());
    assert!(s.vm_paused());
    assert_eq!(
        s.resume_paused_vm_request(false).unwrap_err().error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("line")
        }
    );
    answer(s)
}

fn check_kernel_binding(session: &mut Session) {
    let wait = session
        .eval_request(r#"InputString["kernel"]"#)
        .unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("kernel")
        }
    );
    assert_eq!(
        session.resume_eval_request_with_input("ok").unwrap().value,
        rum_core::Expr::string("ok")
    );

    // Input alone also works as a host extension. Re-registering the same
    // catalog handler withdraws its grant until the trusted installer runs.
    let input = session
        .registered_builtin_specs()
        .find(|spec| spec.name == "InputString")
        .copied()
        .unwrap();
    session.register_builtin(input);
    let denied = session.eval_request("InputString[]").unwrap_err();
    assert!(
        matches!(denied.error, SessionRequestError::Other { message }
        if message.contains("unsupported handler or attributes for InputString"))
    );
    assert!(session.pending_input_request().is_none());
}

#[test]
fn default_vm_construction_and_reset_keep_engine_and_wake_channels() {
    // The independent unpaused request must surface the input directly.
    let mut direct = Session::new();
    rum_stdlib::install_core(&mut direct);
    assert_eq!(
        direct.eval_request(INPUT).unwrap_err().error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("line")
        }
    );
    let expected = answer(&mut direct);
    assert!(expected.prints.is_empty() && expected.trace.is_empty());
    let mut pinned = Session::new_suspension_vm();
    check_kernel_binding(&mut pinned);
    rum_stdlib::install_core(&mut pinned);
    assert_eq!(pause_then_input(&mut pinned, "pinned VM"), expected);
    let mut stepping = HostSession::builder().build_suspension_vm();
    stepping.pause_handle().request_pause();
    assert!(matches!(stepping.eval("6*7"), HostVmOutcome::Paused { .. }));
    assert!(
        matches!(stepping.resume(), HostVmOutcome::Evaluation(HostEvalOutcome::Success(done)) if done.value.text == "42")
    );

    crate::session::assert_missing_debugger_handle_fails_before_the_request();
    // Capture a trigger *before* an installer substitutes an entire Session.
    // The host must use the final session, even after such a substitution.
    let (tx, rx) = std::sync::mpsc::channel();
    let mut replaced = HostSession::builder()
        .with_builtin_installer(move |s| {
            tx.send(s.vm_pause_handle().unwrap()).unwrap();
            *s = Session::new();
            rum_stdlib::install_core(s);
        })
        .build_suspension_vm();
    rx.recv().unwrap().request_pause();
    assert!(matches!(replaced.eval("6*7"),
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(done)) if done.value.text == "42"));
    replaced.pause_handle().request_pause();
    assert!(matches!(
        replaced.eval("41+1"),
        HostVmOutcome::Paused { .. }
    ));
    assert!(matches!(replaced.resume(),
        HostVmOutcome::Evaluation(HostEvalOutcome::Success(done)) if done.value.text == "42"));

    for (name, mut session, empty) in [
        ("Session::new", Session::new(), false),
        ("Session::default", Session::default(), false),
        (
            "Session::with_config",
            Session::with_config(SessionConfig::default()),
            true,
        ),
    ] {
        assert_eq!(session.registered_builtin_specs().next().is_none(), empty);
        assert!(
            session.vm_pause_handle().is_some(),
            "{name} must select the VM"
        );
        if !empty {
            check_kernel_binding(&mut session);
        }
        rum_stdlib::install_core(&mut session);
        assert_eq!(pause_then_input(&mut session, name), expected);
    }

    let mut source = HostSession::new();
    assert_eq!(successful_eval(source.eval("restored=42")).value.text, "42");
    let restored = source.snapshot_to_bytes().unwrap();
    for (name, mut host) in [
        ("HostSession::new", HostSession::new()),
        ("HostSession::default", HostSession::default()),
        (
            "build",
            HostSession::builder()
                .with_config(HostConfig::default())
                .build(),
        ),
    ] {
        assert_eq!(pause_then_input(host.runtime_for_test(), name), expected);
        for phase in ["reset", "restore"] {
            let retired = host.cancel_handle();
            let stale = host.runtime_for_test().vm_pause_handle().unwrap();
            assert!(matches!(
                host.eval(INPUT),
                HostEvalOutcome::InputRequired(_)
            ));
            if phase == "reset" {
                host.reset();
            } else {
                host.restore_from_bytes(&restored).unwrap();
                assert_eq!(successful_eval(host.eval("restored")).value.text, "42");
            }
            assert!(host.pending_input_request().is_none());
            stale.request_pause();
            let current = host.cancel_handle();
            assert!(matches!(
                host.eval(INPUT),
                HostEvalOutcome::InputRequired(_)
            ));
            retired.cancel();
            assert_eq!(
                successful_eval(host.resume_with_input("fresh")).value.text,
                r#"List["fresh", 42]"#
            );
            current.cancel();
            assert_eq!(pause_then_input(host.runtime_for_test(), phase), expected);
        }
    }

    let mut bare = HostSession::builder().with_core_builtins(false).build();
    for _ in 0..2 {
        assert!(bare.runtime_for_test().vm_pause_handle().is_some());
        assert_eq!(
            bare.runtime_for_test().registered_builtin_specs().count(),
            0
        );
        assert_eq!(
            successful_eval(bare.eval("Plus[1,2]")).value.text,
            "Plus[1, 2]"
        );
        bare.reset();
    }
}
