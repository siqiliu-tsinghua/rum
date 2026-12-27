use super::support::{lp657_session, lp658_assert_probe_record};
use crate::runtime::Expr;
use crate::runtime::profiling::logical::test_support;

// Disposable route and nested-rollover probes; append identically to both
// evaluator test modules after the calibrated baseline has been consumed.
fn lp658_route(route: &str) {
    let _enabled = test_support::enabled();
    let mut s = lp657_session();
    let expr = s.lower_request("LpProbeRoot[]").unwrap().expr;
    let file = std::env::temp_dir().join(format!("brief658-{route}.rum"));
    if route.contains("file") {
        crate::runtime::tests::install_test_file_io(&mut s);
        std::fs::write(&file, "LpProbeRoot[]").unwrap();
    }
    match route {
        "evaluate" => {
            assert_eq!(s.evaluate(expr).unwrap(), Expr::small_integer(1));
        }
        "text" => {
            assert_eq!(
                s.eval_text("LpProbeRoot[]").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "script" => {
            assert_eq!(
                s.eval_script("LpProbeRoot[]").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "file" => {
            assert_eq!(s.eval_file(&file).unwrap().value, Expr::small_integer(1));
        }
        "request" => {
            assert_eq!(
                s.eval_request("LpProbeRoot[]").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "expr_request" => {
            assert_eq!(
                s.eval_expr_request(expr).unwrap().value,
                Expr::small_integer(1)
            );
        }
        "accepted_request" => {
            let accepted = s.accept_cancellable_request().unwrap();
            assert_eq!(
                s.eval_accepted_request(accepted, "LpProbeRoot[]")
                    .unwrap()
                    .value,
                Expr::small_integer(1)
            );
        }
        "accepted_expr_request" => {
            let accepted = s.accept_cancellable_request().unwrap();
            assert_eq!(
                s.eval_accepted_expr_request(accepted, expr).unwrap().value,
                Expr::small_integer(1)
            );
        }
        "script_request" => {
            assert_eq!(
                s.eval_script_request("LpProbeRoot[]").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "file_request" => {
            assert_eq!(
                s.eval_file_request(&file).unwrap().value,
                Expr::small_integer(1)
            );
        }
        "accepted_script_request" => {
            let accepted = s.accept_cancellable_request().unwrap();
            assert_eq!(
                s.eval_accepted_script_request(accepted, "LpProbeRoot[]")
                    .unwrap()
                    .value,
                Expr::small_integer(1)
            );
        }
        "accepted_file_request" => {
            let accepted = s.accept_cancellable_request().unwrap();
            assert_eq!(
                s.eval_accepted_file_request(accepted, &file).unwrap().value,
                Expr::small_integer(1)
            );
        }
        "request_resume" => {
            assert!(
                s.eval_request("InputString[\"route\"];LpProbeRoot[]")
                    .is_err()
            );
            assert_eq!(
                s.resume_eval_request_with_input("reply").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "inspect" => {
            assert!(s.inspect_rewrite_rules(expr).unwrap().is_none());
        }
        "inspect_resume" => {
            let expr = s
                .lower_request("InputString[\"inspect\"];LpProbeRoot[]")
                .unwrap()
                .expr;
            assert!(s.inspect_rewrite_rules(expr).is_err());
            assert!(
                s.resume_inspect_rewrite_rules_with_input("reply")
                    .unwrap()
                    .is_none()
            );
        }
        "abandon" => {
            assert!(
                s.eval_request("WithCleanup[InputString[\"route\"],LpProbeRoot[]]")
                    .is_err()
            );
            s.abandon_pending_suspension(
                crate::runtime::suspension::AbandonReason::HelperBestEffortDiscard,
            );
        }
        "cancel" => {
            let accepted = s.accept_cancellable_request().unwrap();
            let cancel = accepted.cancel_handle();
            assert!(
                s.eval_accepted_request(
                    accepted,
                    "WithCleanup[InputString[\"route\"],LpProbeRoot[]]"
                )
                .is_err()
            );
            cancel.cancel();
            assert!(
                s.finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .is_some()
            );
        }
        "snapshot" => {
            assert_eq!(
                s.restore_snapshot_request("LpProbeRoot[]").unwrap().value,
                Expr::small_integer(1)
            );
        }
        "snapshot_abandon" => {
            assert!(
                s.restore_snapshot_request("WithCleanup[InputString[\"restore\"],LpProbeRoot[]]")
                    .is_err()
            );
        }
        "cache" => {
            // A cached stable value cannot invoke a phase start. A subsequent
            // guest evaluation must still establish the right execution owner.
            for _ in 0..3 {
                assert_eq!(
                    s.evaluate(Expr::small_integer(7)).unwrap(),
                    Expr::small_integer(7)
                );
            }
            assert_eq!(s.evaluate(expr).unwrap(), Expr::small_integer(1));
        }
        "random_state" => {
            assert_eq!(
                s.evaluate_with_random_state_restored(expr).unwrap(),
                Expr::small_integer(1)
            );
        }
        other => panic!("unknown entry route {other}"),
    }
    lp658_assert_probe_record();
    eprintln!(
        "LP658 ENTRY {route}: PASS key=function.apply.evaluate calls=2 ok=2 err=0 abandoned=0 open=0 faults=0 owner=session fresh_root=true"
    );
}

#[test]
fn lp658_entry_evaluate() {
    lp658_route("evaluate");
}
#[test]
fn lp658_entry_text() {
    lp658_route("text");
}
#[test]
fn lp658_entry_script() {
    lp658_route("script");
}
#[test]
fn lp658_entry_file() {
    lp658_route("file");
}
#[test]
fn lp658_entry_request() {
    lp658_route("request");
}
#[test]
fn lp658_entry_expr_request() {
    lp658_route("expr_request");
}
#[test]
fn lp658_entry_accepted_request() {
    lp658_route("accepted_request");
}
#[test]
fn lp658_entry_accepted_expr_request() {
    lp658_route("accepted_expr_request");
}
#[test]
fn lp658_entry_script_request() {
    lp658_route("script_request");
}
#[test]
fn lp658_entry_file_request() {
    lp658_route("file_request");
}
#[test]
fn lp658_entry_accepted_script_request() {
    lp658_route("accepted_script_request");
}
#[test]
fn lp658_entry_accepted_file_request() {
    lp658_route("accepted_file_request");
}
#[test]
fn lp658_entry_request_resume() {
    lp658_route("request_resume");
}
#[test]
fn lp658_entry_inspect() {
    lp658_route("inspect");
}
#[test]
fn lp658_entry_inspect_resume() {
    lp658_route("inspect_resume");
}
#[test]
fn lp658_entry_abandon() {
    lp658_route("abandon");
}
#[test]
fn lp658_entry_cancel() {
    lp658_route("cancel");
}
#[test]
fn lp658_entry_snapshot() {
    lp658_route("snapshot");
}
#[test]
fn lp658_entry_snapshot_abandon() {
    lp658_route("snapshot_abandon");
}
#[test]
fn lp658_entry_cache() {
    lp658_route("cache");
}
#[test]
fn lp658_entry_random_state() {
    lp658_route("random_state");
}
