//! A forced gensym sweep must keep every live `Module` definition whose sole
//! owner is builtin state, and must reclaim it once that owner releases it.
use crate::install_core;
use rum_core::{Atom, Expr, Symbol};
use rum_runtime::kernel_api::BuiltinSpec;
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};

const SUBCASE_ENV: &str = "RUM_GENSYM_GC_WATERMARK_SUBCASE";

fn installed() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session
}

fn register_saved(session: &mut Session, original: &'static str, saved: &'static str) {
    let spec = *session
        .registered_builtin_specs()
        .find(|spec| spec.name == original)
        .unwrap_or_else(|| panic!("{original} should be installed"));
    session.register_builtin(BuiltinSpec {
        name: saved,
        ..spec
    });
}

fn in_gensym_sweep_subprocess(subcase: &str) -> bool {
    let Ok(actual) = std::env::var(SUBCASE_ENV) else {
        return false;
    };
    assert_eq!(actual, subcase);
    true
}

fn run_gensym_sweep_subprocess(test_function: &str, subcase: &str) {
    let current_exe = std::env::current_exe().unwrap();
    let test_name = format!(
        "{}::{test_function}",
        module_path!()
            .strip_prefix("rum_stdlib::")
            .unwrap_or(module_path!())
    );
    let output = std::process::Command::new(current_exe)
        .arg("--exact")
        .arg(&test_name)
        .arg("--test-threads=1")
        .env(SUBCASE_ENV, subcase)
        .env("RUM_GENSYM_GC_THRESHOLD", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "gensym sweep subcase {subcase} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn eval(session: &mut Session, source: &str) -> String {
    session
        .eval_request(source)
        .unwrap_or_else(|failure| panic!("{source} failed: {:?}", failure.error))
        .value
        .to_string()
}

fn held_history_symbol(history: &Expr, index: usize) -> Symbol {
    let Expr::Call { args, .. } = history else {
        panic!("expected a fold history list, got {history}");
    };
    let Expr::Call { args: held, .. } = &args[index] else {
        panic!("expected a held history item, got {}", args[index]);
    };
    match &held[0] {
        Expr::Atom(Atom::Symbol(symbol)) => *symbol,
        other => panic!("expected a held symbol, got {other}"),
    }
}

const SAVED_FOLD_BODY: &str = "SavedFold[Function[{a,i},If[i==1,Module[{x=711},Hold[x]],\
If[i==2,0,Module[{y=712},Hold[y]]]]],0,{1,2,3}]";

#[test]
fn saved_native_fold_list_keeps_history_only_gensym_across_sweep() {
    const SUBCASE: &str = "saved-fold-history";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "saved_native_fold_list_keeps_history_only_gensym_across_sweep",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    // The third callback's Module finish forces a sweep while the first
    // callback's held gensym is owned only by the saved cursor's history.
    assert_eq!(
        eval(
            &mut session,
            &format!("ReleaseHold[Part[{SAVED_FOLD_BODY}, 2]]")
        ),
        "711"
    );
    // Once the returned history is dropped, the same sweep must reclaim it.
    let history = session.eval_request(SAVED_FOLD_BODY).unwrap().value;
    let symbol = held_history_symbol(&history, 1);
    assert!(symbol.name().starts_with("x$"), "{symbol}");
    drop(history);
    eval(
        &mut session,
        "Module[{gcFoldTrigger}, gcFoldTrigger = 1; Hold[gcFoldTrigger]]",
    );
    assert_eq!(
        eval(&mut session, &symbol.to_string()),
        symbol.to_string(),
        "the released history item must be collected"
    );
}

#[test]
fn fold_list_positive_controls_keep_the_history_candidate() {
    const SUBCASE: &str = "fold-list-controls";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "fold_list_positive_controls_keep_the_history_candidate",
            SUBCASE,
        );
        return;
    }
    // Canonical VM route: the cursor lives on the traced machine.
    let mut session = installed();
    let vm_route = SAVED_FOLD_BODY.replacen("SavedFold", "FoldList", 1);
    assert_eq!(
        eval(&mut session, &format!("ReleaseHold[Part[{vm_route}, 2]]")),
        "711"
    );
    // A session definition anchor keeps the first item live on any route.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    let anchored = SAVED_FOLD_BODY.replacen(
        "Module[{x=711},Hold[x]]",
        "Module[{x=711},gcAnchor=Hold[x];Hold[x]]",
        1,
    );
    assert_eq!(
        eval(&mut session, &format!("ReleaseHold[Part[{anchored}, 2]]")),
        "711"
    );
    assert_eq!(eval(&mut session, "ReleaseHold[gcAnchor]"), "711");
    // A real wait parks the cursor in a traced suspension frame instead.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    let parked = SAVED_FOLD_BODY.replacen("If[i==2,0,", "If[i==2,InputString[\"wait\"],", 1);
    let failure = session
        .eval_request(&format!("ReleaseHold[Part[{parked}, 2]]"))
        .unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: rum_runtime::RuntimeInputRequest::new("wait")
        }
    );
    let resumed = session.resume_eval_request_with_input("go").unwrap();
    assert_eq!(resumed.value.to_string(), "711");
}

#[test]
fn saved_native_fold_list_survives_without_a_forced_sweep() {
    // Default watermark: no sweep runs, so the saved route stays correct.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    assert_eq!(
        eval(
            &mut session,
            &format!("ReleaseHold[Part[{SAVED_FOLD_BODY}, 2]]")
        ),
        "711"
    );
}

#[test]
fn saved_native_with_cleanup_keeps_primary_outcome_across_cleanup_sweep() {
    const SUBCASE: &str = "with-cleanup-native";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "saved_native_with_cleanup_keeps_primary_outcome_across_cleanup_sweep",
            SUBCASE,
        );
        return;
    }
    let source = "ReleaseHold[SavedWithCleanup[Module[{x=711},Hold[x]],\
Module[{gcCleanupTrigger}, gcCleanupTrigger = 1; Hold[gcCleanupTrigger]]]]";
    let mut session = installed();
    register_saved(&mut session, "WithCleanup", "SavedWithCleanup");
    // The cleanup's Module finish forces a sweep while the primary value is
    // held only by the native handler's local across the cleanup evaluation.
    assert_eq!(eval(&mut session, source), "711");
}

#[test]
fn with_cleanup_default_guest_route_keeps_primary_outcome_across_cleanup_sweep() {
    const SUBCASE: &str = "with-cleanup-vm";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "with_cleanup_default_guest_route_keeps_primary_outcome_across_cleanup_sweep",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    // The VM route parks the primary outcome on its machine before the
    // cleanup runs, so the same forced sweep must not collect the gensym.
    assert_eq!(
        eval(
            &mut session,
            "ReleaseHold[WithCleanup[Module[{x=711},Hold[x]],\
Module[{gcCleanupTrigger}, gcCleanupTrigger = 1; Hold[gcCleanupTrigger]]]]"
        ),
        "711"
    );
}

#[test]
fn cancelled_block_retirement_keeps_restored_definitions() {
    const SUBCASE: &str = "cancel-retirement";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "cancelled_block_retirement_keeps_restored_definitions",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    assert_eq!(
        eval(
            &mut session,
            "Module[{x}, x = 42; gcCancelSaved = Hold[x]; 0]"
        ),
        "0"
    );
    let accepted = session.accept_cancellable_request().unwrap();
    let cancel = accepted.cancel_handle();
    let failure = session
        .eval_accepted_request(
            accepted,
            "Block[{gcCancelSaved}, Module[{y=1}, \
CompoundExpression[gcCancelOther = Hold[y], InputString[\"cancel: \"]]]]",
        )
        .unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: rum_runtime::RuntimeInputRequest::new("cancel: ")
        }
    );
    cancel.cancel();
    let response = session.resume_eval_request_with_input("ignored").unwrap();
    assert_eq!(response.termination, Some(EvalTerminationReason::Cancelled));
    // The inner Module's retirement forces a sweep while the Block restore
    // still owns gcCancelSaved's definition. Both must survive it.
    assert_eq!(eval(&mut session, "ReleaseHold[gcCancelSaved]"), "42");
    assert_eq!(eval(&mut session, "ReleaseHold[gcCancelOther]"), "1");
}

#[test]
fn option_driver_reply_keeps_its_gensym_across_consumer_sweep() {
    const SUBCASE: &str = "option-reply";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "option_driver_reply_keeps_its_gensym_across_consumer_sweep",
            SUBCASE,
        );
        return;
    }
    // The resolved SameTest reply is the sole owner of its Module gensym
    // while the consumer runs its comparisons; a comparison-local Module
    // finish forces the sweep. ContainsExactly reads the reply afterwards.
    let source = r#"ContainsExactly[{1}, {1}, SameTest :> Module[{x=711},
Function[{a, b}, Module[{t}, t = 1; Hold[t]]; If[x == 711, True, False]]]]"#;
    let mut session = installed();
    assert_eq!(eval(&mut session, source), "True");
    let mut session = installed();
    assert_eq!(
        eval(
            &mut session,
            &format!("MemoryConstrained[{source}, 1000000000, blocked]")
        ),
        "True"
    );
    // A saved handler borrows the resolved comparator from the active
    // prefix. A real pair wait must transfer that root into the receiver.
    for armed in [false, true] {
        for wait in [false, true] {
            let mut session = installed();
            register_saved(&mut session, "ContainsExactly", "SavedExactly");
            let mut saved = source.replace("ContainsExactly", "SavedExactly");
            if wait {
                saved = saved.replace("Module[{t}", r#"InputString["pair"];Module[{t}"#);
            }
            if armed {
                saved = format!("MemoryConstrained[{saved},1000000000,blocked]");
            }
            if wait {
                let pending = session.eval_request(&saved).unwrap_err();
                assert!(matches!(
                    pending.error,
                    SessionRequestError::InputRequired { .. }
                ));
                let resumed = session.resume_eval_request_with_input("go").unwrap();
                assert_eq!(resumed.value.to_string(), "True");
            } else {
                assert_eq!(eval(&mut session, &saved), "True");
            }
        }
    }
}
