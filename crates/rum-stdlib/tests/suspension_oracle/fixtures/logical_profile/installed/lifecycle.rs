use super::{Counts, Expr, Session, SessionRequestError, session};
use rum_runtime::{Capability, CapabilityPolicy, EvalTerminationReason, LogicalProfileTestLease};

fn history() -> Vec<Counts> {
    Session::logical_profile_test_rows()
        .into_iter()
        .filter(|(key, _)| key.contains("down_value_rhs_eval") && key.contains("historyTrip"))
        .map(|(_, counts)| counts)
        .collect()
}

fn diagnostics(mode: &str, lease: &LogicalProfileTestLease) {
    let mut s = session();
    s.eval_request("historyTrip[x_]:=x+4").unwrap();
    rum_runtime::test_logical_profile_reset(lease);
    assert_eq!(
        s.eval_request("historyTrip[3]").unwrap().value,
        Expr::small_integer(7)
    );
    let prior = history();
    assert_eq!(prior.len(), usize::from(mode != "disabled"));
    for (source, head, tag) in [
        ("RumProfileReset[1]", "RumProfileReset", "argx"),
        ("RumProfileSnapshot[1,2]", "RumProfileSnapshot", "argtu"),
    ] {
        let r = s.eval_request(source).unwrap();
        assert_eq!(r.value, s.lower_text(source).unwrap());
        assert_eq!(r.messages.len(), 1);
        assert_eq!((&*r.messages[0].symbol, &*r.messages[0].tag), (head, tag));
        assert_eq!(history(), prior, "{head} changed history on invalid arity");
    }

    for head in ["RumProfileReset", "RumProfileSnapshot"] {
        for after_wait in [false, true] {
            let call = format!("{head}[]");
            if after_wait {
                let source = format!(r#"InputString["permit"]; {call}"#);
                let wait = s.eval_request(&source).unwrap_err();
                assert!(
                    matches!(wait.error, SessionRequestError::InputRequired { request } if request.prompt=="permit")
                );
            }
            s.set_capability_policy(CapabilityPolicy::allow([
                Capability::Pure,
                Capability::Interactive,
            ]));
            let denied = if after_wait {
                s.resume_eval_request_with_input("ok")
            } else {
                s.eval_request(&call)
            }
            .unwrap();
            assert_eq!(
                denied.value,
                Expr::system_symbol("$Failed"),
                "{head} after_wait={after_wait}"
            );
            assert_eq!(denied.messages.len(), 1);
            let m = &denied.messages[0];
            assert!(m.symbol == "General" && m.tag == "sandbox" && m.text.starts_with(head));
            assert!(s.pending_input_request().is_none());
            assert_eq!(history(), prior, "denied {head} changed history");
            s.set_capability_policy(CapabilityPolicy::unrestricted());
        }
    }
    s.set_capability_policy(CapabilityPolicy::allow([
        Capability::Pure,
        Capability::Diagnostic,
    ]));
    assert_eq!(
        s.eval_request("RumProfileReset[]").unwrap().value,
        Expr::system_symbol("Null")
    );
    assert!(
        Session::logical_profile_test_rows().is_empty(),
        "reset did not clear {mode}"
    );
    assert_eq!(
        s.eval_request(r#"RumProfileSnapshot["installed"]"#)
            .unwrap()
            .value,
        Expr::system_symbol("Null")
    );
    let snapshot = Session::logical_profile_test_rows()
        .into_iter()
        .filter(|(k, _)| k.contains("name: \"RumProfileSnapshot\""))
        .collect::<Vec<_>>();
    if matches!(mode, "timing" | "all") {
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].1, [1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    } else {
        assert!(snapshot.is_empty());
    }
    Session::logical_profile_test_assert_quiescent();
}

fn nested_reset(mode: &str, lease: &LogicalProfileTestLease) {
    let mut s = session();
    s.eval_request(r#"historyTrip[x_]:=(InputString["before"];RumProfileReset[];InputString["after"];RumProfileSnapshot[];x+1)"#).unwrap();
    rum_runtime::test_logical_profile_reset(lease);
    let wait = s.eval_request("historyTrip[6]").unwrap_err();
    assert!(
        matches!(wait.error, SessionRequestError::InputRequired{request} if request.prompt=="before")
    );
    assert_eq!(history().len(), usize::from(mode != "disabled"));
    let wait = s.resume_eval_request_with_input("a").unwrap_err();
    assert!(
        matches!(wait.error, SessionRequestError::InputRequired{request} if request.prompt=="after")
    );
    assert!(
        history().is_empty(),
        "selected rule resurrected after reset"
    );
    let r = s.resume_eval_request_with_input("b").unwrap();
    assert_eq!(r.value, Expr::small_integer(7));
    assert!(r.messages.is_empty() && r.prints.is_empty());
    assert!(history().is_empty(), "old rule completed in new epoch");
    assert!(s.pending_input_request().is_none());
    Session::logical_profile_test_assert_quiescent();
}

fn cancel_and_drop(mode: &str, lease: &LogicalProfileTestLease) {
    for at_second in [false, true] {
        for cancel in [true, false] {
            let mut s = session();
            s.eval_request(r#"historyTrip[x_]:=Module[{v=Input["a"]},(Print[v];Input["b"]+x)]"#)
                .unwrap();
            rum_runtime::test_logical_profile_reset(lease);
            let wait = s.eval_request("result=historyTrip[3]").unwrap_err();
            assert!(
                matches!(wait.error, SessionRequestError::InputRequired{request} if request.prompt=="a")
            );
            if at_second {
                let wait = s.resume_eval_request_with_input("4").unwrap_err();
                assert!(
                    matches!(wait.error, SessionRequestError::InputRequired{request} if request.prompt=="b")
                );
                assert_eq!(wait.prints, ["4"]);
            }
            super::pauses::parked(mode, at_second);
            let before = Session::logical_profile_test_rows();
            if mode == "disabled" {
                assert!(before.is_empty());
            } else {
                for needle in [
                    "down_value_rhs_eval",
                    "definition.rhs.evaluate",
                    "set.rhs.evaluate",
                    "module.eval.total",
                ] {
                    assert!(
                        before
                            .iter()
                            .any(|(key, row)| key.contains(needle) && row[9] == 1),
                        "{needle} {before:?}"
                    );
                }
            }
            if cancel {
                s.request_cancel_handle().cancel();
                let r = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                assert_eq!(r.termination, Some(EvalTerminationReason::Cancelled));
                assert_eq!(r.prints, if at_second { vec!["4"] } else { vec![] });
                assert!(s.pending_input_request().is_none());
            } else {
                drop(s);
            }
            let after = Session::logical_profile_test_rows();
            for (key, mut expected) in before {
                let open = expected[9];
                expected[9] = 0;
                expected[0] += open;
                if cancel {
                    expected[2] += open;
                    expected[7] += open;
                } else {
                    expected[8] += open;
                }
                let actual = after.iter().find(|(k, _)| k == &key).unwrap();
                assert_eq!(
                    actual.1, expected,
                    "{mode} {key} cancel={cancel} second={at_second}"
                );
            }
            Session::logical_profile_test_assert_quiescent();
        }
    }
}

pub(super) fn check(mode: &str, lease: &LogicalProfileTestLease) {
    cancel_and_drop(mode, lease);
    nested_reset(mode, lease);
    diagnostics(mode, lease);
}
