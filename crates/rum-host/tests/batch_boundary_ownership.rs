//! Host batch cancellation/reset and runtime source restore ownership.
use rum_host::{
    BoundedDestruction, ClosurePrintSink, HostConfig, HostEvalOutcome, HostFailureCode,
    HostSession, HostTerminationReason,
};
use rum_runtime::kernel_api::{FileIo, FileIoError, FileIoProvider, FileProbe, FileWriteMode};
use rum_runtime::{RuntimeInputRequest, Session, SessionRequestError};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const OUTER: &str = "Global`marker=5\nAppendTo[Global`log,1]\nGet[\"Inner`\"]\n99";
const INNER: &str = "AppendTo[Global`log,2]\nInputString[\"p: \"]\n7";
struct Files(BTreeMap<String, String>);
impl BoundedDestruction for Files {}
impl FileIo for Files {
    fn read_to_string(&self, path: &Path) -> Result<String, FileIoError> {
        self.0
            .get(path.file_name().unwrap().to_str().unwrap())
            .cloned()
            .ok_or_else(|| FileIoError::new("missing batch test file"))
    }
    fn probe(&self, path: &Path) -> FileProbe {
        if self
            .0
            .contains_key(path.file_name().unwrap().to_str().unwrap())
        {
            FileProbe::file(path.to_owned())
        } else {
            FileProbe::missing()
        }
    }
    fn write_string(&self, _: &Path, _: &str, _: FileWriteMode) -> Result<(), FileIoError> {
        Err(FileIoError::new("read-only"))
    }
}
fn provider(files: &[(&str, &str)]) -> FileIoProvider {
    FileIoProvider::new(Files(
        files
            .iter()
            .map(|(p, s)| ((*p).into(), (*s).into()))
            .collect(),
    ))
}
fn session(files: &[(&str, &str)]) -> HostSession {
    HostSession::builder()
        .with_config(HostConfig {
            file_io: Some(provider(files)),
            ..HostConfig::default()
        })
        .build()
}
fn value(outcome: HostEvalOutcome, expected: &str) {
    match outcome {
        HostEvalOutcome::Success(s) => {
            assert_eq!(s.value.text, expected);
            assert!(s.termination.is_none());
        }
        other => panic!("expected {expected}, got {other:?}"),
    }
}
fn suspended(outcome: HostEvalOutcome, prompt: &str) {
    match outcome {
        HostEvalOutcome::InputRequired(s) => assert_eq!(s.request.prompt, prompt),
        other => panic!("expected suspension, got {other:?}"),
    }
}
fn cancelled(outcome: HostEvalOutcome) {
    match outcome {
        HostEvalOutcome::Success(s) => {
            assert_eq!(s.termination, Some(HostTerminationReason::Cancelled))
        }
        other => panic!("expected usable cancellation, got {other:?}"),
    }
}
fn no_resume(s: &mut HostSession) {
    match s.resume_with_input("unused") {
        HostEvalOutcome::Failure(f) => {
            assert_eq!(f.code, HostFailureCode::Other);
            assert!(f.message.contains("no suspended evaluation"));
        }
        other => panic!("expected no suspension, got {other:?}"),
    }
}

#[test]
fn nested_public_file_cancellation_keeps_host_usable() {
    let mut s = session(&[("Outer.rum", OUTER), ("Inner.rum", INNER)]);
    value(s.eval("Global`log={}; Global`marker=0"), "0");
    let old = s.cancel_handle();
    suspended(s.eval_file("Outer.rum"), "p: ");
    assert!(s.pending_input_request().is_some());
    no_resume(&mut s);
    old.cancel();
    cancelled(s.resume_with_input("unused"));
    assert!(s.pending_input_request().is_none());
    value(
        s.eval("{Global`log, Global`marker, $InputFileName}"),
        "List[List[], 0, \"\"]",
    );
    value(s.eval("1+1"), "2");
    suspended(s.eval("InputString[\"fresh: \"]"), "fresh: ");
    old.cancel();
    value(s.resume_with_input("fresh"), "\"fresh\"");
}

#[test]
fn reset_nested_public_file_runs_no_guest_cleanup() {
    let mut s = session(&[
        (
            "Outer.rum",
            "Global`marker=5\nPrint[\"prefix\"]\nWithCleanup[Get[\"Inner`\"],Print[\"cleanup\"]]\n99",
        ),
        ("Inner.rum", "InputString[\"p: \"]\n7"),
    ]);
    let prints = Arc::new(Mutex::new(Vec::new()));
    let sink = prints.clone();
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |line| {
        sink.lock().unwrap().push(line.to_string());
    }));
    let old = s.cancel_handle();
    suspended(s.eval_file("Outer.rum"), "p: ");
    assert!(s.pending_input_request().is_some());
    s.reset();
    assert_eq!(*prints.lock().unwrap(), vec!["prefix"]);
    assert!(s.pending_input_request().is_none());
    old.cancel();
    value(s.eval("1+1"), "2");
    no_resume(&mut s);
}

fn source_session(files: &[(&str, &str)]) -> Session {
    let mut s = Session::with_config(Default::default());
    s.set_file_io(Some(provider(files)));
    rum_stdlib::install_core(&mut s);
    s
}

fn source_value(s: &mut Session, form: &str, expected: &str) {
    let result = s.eval_request(form).unwrap();
    assert!(result.termination.is_none());
    assert_eq!(result.value.to_string(), expected);
}

fn source_retired(s: &mut Session) {
    assert!(s.pending_input_request().is_none());
    assert_eq!(
        s.resume_eval_request_with_input("unused")
            .unwrap_err()
            .error,
        SessionRequestError::Other {
            message: "no suspended evaluation is waiting for host input".into(),
        }
    );
}

fn failed_input_restore(files: &[(&str, &str)], source: &str) {
    // Prove the batch actually suspends at the intended child, including
    // when reached through nested file loads.
    let mut batch = source_session(files);
    let request = RuntimeInputRequest::new("p: ");
    let parked = batch.eval_snapshot_restore_request(source).unwrap_err();
    assert_eq!(batch.pending_input_request(), Some(&request));
    assert_eq!(parked.error, SessionRequestError::InputRequired { request });
    batch.request_cancel_handle().cancel();
    let cancelled = batch
        .finish_cancelled_pending_evaluation_request()
        .unwrap()
        .unwrap();
    assert_eq!(
        cancelled.termination,
        Some(rum_runtime::EvalTerminationReason::Cancelled)
    );

    // The caller of the source API supplies its own fresh session.
    let mut s = source_session(files);
    source_value(&mut s, "old=9", "9");
    let old = s.request_cancel_handle();
    s = source_session(files);
    let owner = s.request_cancel_handle();
    let failure = s.restore_snapshot_request(source).unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::Other {
            message: "snapshot restore unexpectedly requested input".into(),
        }
    );
    assert!(failure.messages.is_empty() && failure.prints.is_empty() && failure.trace.is_empty());
    source_value(&mut s, "{x, y}", "List[1, y]");
    source_value(&mut s, "old", "old");
    source_retired(&mut s);
    source_value(&mut s, "1+1", "2");
    assert_eq!(
        s.eval_request("InputString[\"fresh: \"]")
            .unwrap_err()
            .error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("fresh: ")
        }
    );
    old.cancel();
    owner.cancel();
    let done = s.resume_eval_request_with_input("fresh").unwrap();
    assert!(done.termination.is_none());
    assert_eq!(done.value.to_string(), "\"fresh\"");
}

#[test]
fn input_restore_failure_retires_owner_preserving_partial_state() {
    failed_input_restore(&[], "x=1\nInputString[\"p: \"]\ny=2");
}

#[test]
fn nested_input_restore_failure_retires_owner_preserving_partial_state() {
    let files = [
        ("Outer.rum", "x=2\nGet[\"Inner`\"]\nx=3"),
        ("Inner.rum", "x=4\nInputString[\"p: \"]\nx=5"),
    ];
    failed_input_restore(&files, "x=1\nGet[\"Outer`\"]\ny=2");
}

#[test]
fn throw_restore_failure_control_keeps_partial_state_usable() {
    let mut s = source_session(&[]);
    let failure = s
        .restore_snapshot_request("x=1\nThrow[3]\ny=2")
        .unwrap_err();
    assert!(
        matches!(
            failure.error,
            SessionRequestError::Other { ref message } if message.starts_with("uncaught throw: 3")
        ),
        "{failure:?}"
    );
    source_value(&mut s, "{x,y}", "List[1, y]");
    source_retired(&mut s);
}

#[test]
fn snapshot_of_blocked_file_keeps_visible_prefix_and_discards_rollback_and_cleanup() {
    let mut s = session(&[
        (
            "Outer.rum",
            "Global`marker=5\nPrint[\"prefix\"]\nWithCleanup[Get[\"Inner`\"],Print[\"cleanup\"]]\nGlobal`tail=99",
        ),
        (
            "Inner.rum",
            "Global`nested=7\nInputString[\"p: \"]\nGlobal`tail=88",
        ),
    ]);
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    s.set_print_sink(ClosurePrintSink::assert_bounded_destruction(move |line| {
        sink.lock().unwrap().push(line.to_string());
    }));
    value(s.eval("marker=0"), "0");
    let old = s.cancel_handle();
    suspended(s.eval_file("Outer.rum"), "p: ");
    let wait = s.pending_input_request().unwrap();
    let bytes = s.snapshot_to_bytes().unwrap();
    assert_eq!(s.pending_input_request().as_ref(), Some(&wait));
    assert_eq!(
        s.restore_from_bytes(b"marker=9").unwrap_err().code,
        HostFailureCode::Other
    );
    assert_eq!(s.pending_input_request(), Some(wait));
    no_resume(&mut s);
    s.restore_from_bytes(&bytes).unwrap();
    assert!(s.pending_input_request().is_none());
    old.cancel();
    value(
        s.eval("{marker,nested,tail,$InputFileName}"),
        "List[5, 7, tail, \"\"]",
    );
    assert_eq!(*lines.lock().unwrap(), ["prefix"]);
    no_resume(&mut s);
}
