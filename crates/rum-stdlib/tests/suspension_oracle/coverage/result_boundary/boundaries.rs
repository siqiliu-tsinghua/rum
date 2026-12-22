use super::{
    COMPOUND, OPERATIONS,
    routes::{clean, installed, spec},
};
use crate::oracle::support::session;
use rum_core::Expr;
use rum_runtime::{
    BuiltinFn, BuiltinSpec, EvalError, RuntimeInputRequest, SessionRequestError,
    kernel_api::MemoryGrowthContract,
};

#[test]
fn inheritance_and_identical_registration_cannot_grant_the_catalog_route() {
    for &(name, _) in OPERATIONS {
        for inherited in [true, false] {
            let mut s = session::new();
            let mut submitted = spec(&s, name);
            if inherited {
                submitted.handler = None;
            }
            s.register_builtin(submitted);
            assert!(spec(&s, name).handler.is_some());
            let failure = s.eval_request(&format!("{name}[wrote=1]")).unwrap_err();
            assert!(
                matches!(&failure.error, SessionRequestError::Other {message}
                    if message.contains(&format!("unsupported handler or attributes for {name}"))),
                "{name} inherited={inherited} {failure:?}"
            );
            assert_eq!(
                s.eval_request("wrote").unwrap().value,
                s.lower_text("wrote").unwrap()
            );
            clean(&mut s);
        }
    }
}

#[test]
fn fabricated_stops_fail_closed_before_and_after_real_input() {
    let callbacks: [(&str, BuiltinFn); 3] = [
        ("FakeInput", |_, _, _| {
            Err(EvalError::InputRequired {
                request: RuntimeInputRequest::new("invented"),
            })
        }),
        ("FakePause", |_, _, _| Err(EvalError::VmPaused)),
        ("Fail", |_, _, _| {
            Err(EvalError::InvalidInteger {
                literal: "invalid".into(),
            })
        }),
    ];
    for name in [COMPOUND, "Fold"] {
        let owner = if name == COMPOUND { COMPOUND } else { "Saved" };
        for exit in [
            "FakeInput[]",
            "FakePause[]",
            "Fail[]",
            "Throw[37]",
            "10",
            "rebind",
        ] {
            for after in [false, true] {
                if !after && exit == "rebind" {
                    continue;
                }
                let mut s = installed(name);
                if name == COMPOUND {
                    let mut limits = s.resource_limits();
                    limits.eval_memory_limit = Some(1_000_000_000);
                    s.set_resource_limits(limits);
                }
                for (key, f) in callbacks {
                    s.register_builtin(BuiltinSpec::ordinary(
                        key,
                        "test exit",
                        f,
                        MemoryGrowthContract::Incremental,
                    ));
                }
                let first = if after { r#"InputString["real"]"# } else { "1" };
                let last = if exit == "rebind" { "10" } else { exit };
                let call = if name == COMPOUND {
                    format!("CompoundExpression[{first},{last},42]")
                } else {
                    format!("Saved[Function[{{a,b}},If[b==1,{first},{last}]],0,{{1,2}}]")
                };
                let mut out = s.eval_request(&format!(r#"Catch[({call};Print["outer"];42)]"#));
                if after {
                    let wait = out.unwrap_err();
                    assert_eq!(
                        wait.error,
                        SessionRequestError::InputRequired {
                            request: RuntimeInputRequest::new("real")
                        }
                    );
                    assert!(wait.prints.is_empty() && !s.vm_paused());
                    if exit == "rebind" {
                        s.register_builtin(spec(&s, owner));
                    }
                    out = s.resume_eval_request_with_input("answer");
                }
                if exit == "10" || exit == "Throw[37]" {
                    let done = out.unwrap();
                    if exit == "10" {
                        assert_eq!(done.value, Expr::small_integer(42));
                        assert_eq!(done.prints, ["outer"]);
                    } else {
                        assert_eq!(done.value, Expr::small_integer(37));
                        assert!(done.prints.is_empty());
                    }
                } else {
                    let failure = out.unwrap_err();
                    assert!(failure.prints.is_empty() && failure.messages.is_empty());
                    match exit {
                        "Fail[]" => assert_eq!(
                            failure.error,
                            SessionRequestError::InvalidInteger {
                                literal: "invalid".into()
                            }
                        ),
                        "rebind" => assert!(
                            matches!(&failure.error, SessionRequestError::Other {message}
                            if message.contains("stale VM binding") && message.contains(owner)),
                            "{failure:?}"
                        ),
                        "FakeInput[]" | "FakePause[]" => assert_eq!(
                            failure.error,
                            SessionRequestError::Other {
                                message: "suspension VM: invalid native input slot".into()
                            }
                        ),
                        _ => panic!("unexpected case {exit}"),
                    }
                }
                if name == COMPOUND {
                    let stats = s.accounting_shadow().unwrap().snapshot();
                    assert!(stats.callbacks > 0 && stats.live == 0 && stats.pushes == stats.pops);
                }
                clean(&mut s);
                println!("E2 boundary {owner} after={after} exit={exit} clean PASS");
            }
        }
    }
}
