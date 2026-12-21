//! Exercise the installed VM cursor and the same builtin rebound as a native
//! handler. Only the latter uses the retained merge loop for these options.
use rum_runtime::kernel_api::BuiltinSpec;
use rum_runtime::{Session, SessionRequestError};

#[derive(Clone, Copy, Debug)]
enum Route {
    Rebound,
    Vm,
}

impl Route {
    fn session(self, name: &str) -> Session {
        let mut session = Session::new();
        crate::install_core(&mut session);
        if let Self::Rebound = self {
            let spec = *session
                .registered_builtin_specs()
                .find(|s| s.name == name)
                .unwrap();
            session.register_builtin(BuiltinSpec {
                attributes: spec.attributes,
                capability: spec.capability,
                messages: spec.messages,
                ..BuiltinSpec::ordinary(
                    spec.name,
                    "Exercise the original option consumer through native re-entry",
                    spec.handler.unwrap(),
                    spec.memory_growth,
                )
            });
        }
        session
    }
}

#[test]
fn unarmed_consumers_leave_the_shadow_and_ledger_unallocated() {
    for route in [Route::Rebound, Route::Vm] {
        for (name, call, expected) in [
            (
                "DuplicateFreeQ",
                "DuplicateFreeQ[{a,b}, SameTest :> (True &)]",
                "False",
            ),
            ("Union", "Union[{b,a}, SameTest :> (True &)]", "List[a]"),
            (
                "AlignColumns",
                r#"AlignColumns[{{"a","b"}}, "Separator" :> "|"]"#,
                r#""a|b""#,
            ),
            (
                "UrlParse",
                r#"Lookup[UrlParse["example.test", "DefaultScheme" :> "https"], "Scheme"]"#,
                r#""https""#,
            ),
        ] {
            let mut session = route.session(name);
            let value = session.eval_text(call).unwrap().value;
            assert_eq!(value.to_string(), expected, "{route:?} {call}");
            assert!(session.accounting_shadow().is_none(), "{route:?} {name}");
            assert!(session.accounting_context().is_none(), "{route:?} {name}");
            assert!(session.retention_snapshot().is_none(), "{route:?} {name}");
        }
    }
}

#[test]
fn last_same_test_in_a_group_wins_and_automatic_clears_it() {
    for route in [Route::Rebound, Route::Vm] {
        for (name, args, custom, automatic) in [
            ("DuplicateFreeQ", "{a,b}", "False", "True"),
            ("ContainsNone", "{a},{b}", "False", "True"),
            ("Union", "{a,b}", "List[a]", "List[a, b]"),
        ] {
            let mut session = route.session(name);
            for (last, expected) in [("True &", custom), ("Automatic", automatic)] {
                let call = format!(
                    r#"{name}[{args}, SameTest -> (True &), {{"SameTest" -> (False &), SameTest :> ({last})}}]"#
                );
                let outcome = session.eval_text(&call).unwrap();
                assert_eq!(outcome.value.to_string(), expected, "{route:?} {call}");
            }
        }
    }
}

#[test]
fn borrowed_same_test_survives_option_and_pair_suspensions() {
    for route in [Route::Rebound, Route::Vm] {
        for (name, args, comparisons, expected) in [
            ("DuplicateFreeQ", "{a,b,c}", 3, "True"),
            ("ContainsNone", "{a,b},{x,y}", 4, "True"),
            ("Union", "{c,b,a}", 3, "List[a, b, c]"),
            ("Intersection", "{a,b},{x,y}", 4, "List[]"),
            ("Complement", "{a,b},{x,y}", 5, "List[a, b]"),
        ] {
            let mut session = route.session(name);
            let call = format!(
                r#"MemoryConstrained[{name}[{args}, SameTest :> (InputString["rule"]; Function[SameQ[InputString["pair"], "yes"]])], 1000000000]"#
            );
            let mut next = session.eval_request(&call);
            for prompt in std::iter::once("rule").chain(std::iter::repeat_n("pair", comparisons)) {
                let err = next.unwrap_err().error;
                let SessionRequestError::InputRequired { request } = err else {
                    panic!("{route:?} {name}: {err:?}");
                };
                assert_eq!(request.prompt, prompt, "{route:?} {name}");
                next = session.resume_eval_request_with_input("no");
            }
            assert_eq!(
                next.unwrap().value.to_string(),
                expected,
                "{route:?} {name}"
            );
            assert!(session.pending_input_request().is_none());
            assert!(
                session
                    .retention_snapshot()
                    .is_none_or(|r| r.live == 0 && r.bytes == Some(0))
            );
        }
    }
}

#[path = "retained_option_consumers/live_source.rs"]
pub(crate) mod live_source;
