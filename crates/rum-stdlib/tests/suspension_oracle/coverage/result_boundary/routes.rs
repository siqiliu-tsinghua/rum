use super::COMPOUND;
use crate::oracle::support::{faults, session};
use rum_core::Expr;
use rum_runtime::{
    BuiltinSpec, EvalTerminationReason, RuntimeInputRequest, Session, SessionRequestError,
};

pub(super) fn spec(s: &Session, name: &str) -> BuiltinSpec {
    *s.registered_builtin_specs()
        .find(|b| b.name == name)
        .unwrap()
}

// Calling through "Saved" must keep using the original operation, even
// when both the supplied head and the current registration disagree.
pub(super) fn installed(name: &str) -> Session {
    let mut s = session::new();
    if name != COMPOUND {
        let original = spec(&s, name);
        s.register_builtin(BuiltinSpec::ordinary(
            "Saved",
            "saved handler",
            original.handler.unwrap(),
            original.memory_growth,
        ));
        s.register_builtin(BuiltinSpec {
            handler: Some(|_, _, _| Ok(Expr::small_integer(91))),
            ..original
        });
        assert_eq!(
            s.eval_request(&format!("{name}[]")).unwrap().value,
            Expr::small_integer(91)
        );
    }
    s
}

pub(super) fn clean(s: &mut Session) {
    assert!(s.pending_input_request().is_none() && !s.vm_paused());
    session::fresh(s).unwrap();
    session::empty_queue(s).unwrap();
}

const SEQUENCE: &str = r#"MemoryConstrained[(
    AppendTo[log,1];Print["prefix"];p=InputString["first"];
    AppendTo[log,2];Print["middle"];q=InputString["second"];System`RouteValue+1
),1000000000]"#;
const FOLD: &str = r#"Saved[Function[{a,b},(
    AppendTo[log,b];
    If[b==1,Print["prefix"];p=InputString["first"]];
    If[b==2,Print["middle"];q=InputString["second"]];
    a+b)],0,{1,2,39}]"#;
const PREDICATE: &str = r#"Saved[Function[x,x+1],0,Function[x,(
    AppendTo[log,x];
    If[x==1,Print["prefix"];p=InputString["first"]];
    If[x==3,Print["middle"];q=InputString["second"]];
    x<4)]]"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Queued,
    Demand,
    Cancel(usize),
    Debugger,
}

fn exercise(name: &str, call: &str, wanted: &str, logs: [&str; 3]) {
    let source = format!(r#"tail=0;v={call};tail=tail+1;Print["outer"];v"#);
    let mut reference = None;
    for mode in [
        Mode::Queued,
        Mode::Demand,
        Mode::Cancel(0),
        Mode::Cancel(1),
        Mode::Debugger,
    ] {
        let mut s = installed(name);
        let faults = faults::Check::new(&s);
        if mode == Mode::Queued {
            if name == COMPOUND {
                s.install_system_own_value("RouteValue", Expr::small_integer(41));
            }
            s.queue_input_response("one");
            s.queue_input_response("two");
        }
        if mode == Mode::Debugger {
            s.vm_pause_handle().unwrap().request_pause();
        }
        let mut out = s.eval_request(&source);
        if mode == Mode::Debugger {
            for step in [true, false] {
                assert_eq!(out.unwrap_err().error, SessionRequestError::Paused);
                assert!(s.vm_paused() && s.pending_input_request().is_none());
                assert!(s.resume_eval_request_with_input("wrong").is_err() && s.vm_paused());
                out = s.resume_paused_vm_request(step);
            }
        }
        if mode != Mode::Queued {
            for (i, (prompt, reply)) in [("first", "one"), ("second", "two")]
                .into_iter()
                .enumerate()
            {
                let expected = RuntimeInputRequest::new(prompt);
                assert_eq!(
                    s.pending_input_request(),
                    Some(&expected),
                    "E2 {name} lost {prompt} wait in {mode:?}: {out:?}"
                );
                let paused = out.as_ref().unwrap_err();
                assert_eq!(
                    paused.error,
                    SessionRequestError::InputRequired {
                        request: expected.clone()
                    }
                );
                assert!(!s.vm_paused() && s.resume_paused_vm_request(false).is_err());
                assert_eq!(s.pending_input_request(), Some(&expected));
                assert_eq!(paused.prints, &["prefix", "middle"][..=i]);
                assert!(paused.messages.is_empty() && paused.trace.is_empty());
                if name == COMPOUND {
                    let stats = s.accounting_shadow().unwrap().snapshot();
                    assert_eq!((stats.suspends, stats.resumes, stats.live), (i + 1, i, 0));
                    if i == 0 {
                        s.accounting_context()
                            .unwrap()
                            .install_system_own_value("RouteValue", Expr::small_integer(41));
                    }
                }
                if mode == Mode::Cancel(i) {
                    s.request_cancel_handle().cancel();
                    let done = s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                    assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
                    assert_eq!(done.prints, paused.prints);
                    let state = s.eval_request("{log,tail}").unwrap().value;
                    assert_eq!(state, s.lower_text(&format!("{{{},0}}", logs[i])).unwrap());
                    break;
                }
                out = s.resume_eval_request_with_input(reply);
            }
        }
        if !matches!(mode, Mode::Cancel(_)) {
            let done = out.unwrap();
            assert_eq!(done.value, s.lower_text(wanted).unwrap());
            assert_eq!(done.prints, ["prefix", "middle", "outer"]);
            assert!(
                done.trace.is_empty() && done.messages.is_empty() && done.termination.is_none()
            );
            let state = s.eval_request("{log,tail,p,q}").unwrap().value;
            assert_eq!(
                state,
                s.lower_text(&format!(r#"{{{},1,"one","two"}}"#, logs[2]))
                    .unwrap()
            );
            if let Some(control) = &reference {
                assert_eq!(control, &done);
            }
            println!(
                "E2 {name} {mode:?} value={} state={state} prints={:?}",
                done.value, done.prints
            );
            reference = Some(done);
        }
        if name == COMPOUND {
            let stats = s.accounting_shadow().unwrap().snapshot();
            let (waits, resumes) = match mode {
                Mode::Queued => (0, 0),
                Mode::Cancel(i) => (i + 1, i),
                _ => (2, 2),
            };
            assert_eq!((stats.suspends, stats.resumes), (waits, resumes));
            assert_eq!(stats.host_mutations, usize::from(mode != Mode::Queued));
            assert!(stats.callbacks > 0 && stats.live == 0 && stats.pushes == stats.pops);
        }
        clean(&mut s);
        faults.assert_unchanged();
    }
}

#[test]
fn accounted_sequence_keeps_the_suffix() {
    exercise(COMPOUND, SEQUENCE, "42", ["{1}", "{1,2}", "{1,2}"]);
}

#[test]
fn saved_fold_keeps_the_suffix() {
    exercise("Fold", FOLD, "42", ["{1}", "{1,2}", "{1,2,39}"]);
}

// The saved FoldList registration is the retained-cursor route: the same
// callback discipline must hold with the history result.
#[test]
fn saved_fold_list_keeps_the_suffix() {
    exercise("FoldList", FOLD, "{0,1,3,42}", ["{1}", "{1,2}", "{1,2,39}"]);
}

#[test]
fn saved_nest_while_list_predicate_keeps_the_history() {
    exercise(
        "NestWhileList",
        PREDICATE,
        "{0,1,2,3,4}",
        ["{0,1}", "{0,1,2,3}", "{0,1,2,3,4}"],
    );
}
