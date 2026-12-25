//! Exercise distinct continuations and alternate implementations explicitly.
//! A final result or a successful wake alone cannot attest memory admission.
use super::{BuiltinSpec, Growth, Session, installed, unique};
use rum_core::Expr;
use rum_runtime::{RuntimeInputRequest, SessionRequestError, kernel_api::EvalError};

fn parked(s: &mut Session, src: &str, prompt: &str) {
    let stopped = s.eval_request(src).unwrap_err();
    assert_eq!(
        stopped.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new(prompt)
        },
        "{src}"
    );
}

#[test]
fn build_rechecks_the_grant_after_an_operand_waits() {
    for replace in [false, true] {
        let mut s = installed();
        parked(&mut s, r#"Extract[{InputString["park"]},{1}]"#, "park");
        if replace {
            s.register_builtin(BuiltinSpec::ordinary(
                "Extract",
                "replacement",
                |_, _, _| Ok(Expr::small_integer(123)),
                Growth::NonAmplifying,
            ));
        }
        let resumed = s.resume_eval_request_with_input("hit");
        if replace {
            assert_eq!(
                resumed.unwrap_err().error,
                SessionRequestError::Other {
                    message: "suspension VM: stale VM binding for Extract".into(),
                }
            );
        } else {
            assert_eq!(resumed.unwrap().value, Expr::string("hit"));
        }
    }
}

#[test]
fn guest_and_prepared_native_reentry_resume_once_into_another_builtin() {
    for name in ["FoldList", "SavedFold"] {
        let mut s = installed();
        if name == "SavedFold" {
            // The in-tree handler drives a native cursor and reenters the
            // guest evaluator. Use registration, never a raw pointer call.
            let spec = unique(s.registered_builtin_specs())["FoldList"];
            s.register_builtin(BuiltinSpec::ordinary(
                "FoldList",
                "withdraw original",
                |_, _, _| panic!("alias forwarded to replacement"),
                Growth::NonAmplifying,
            ));
            s.register_builtin(BuiltinSpec::ordinary(
                name,
                "saved FoldList",
                spec.handler.unwrap(),
                spec.memory_growth,
            ));
        }
        let source = format!(
            r#"ticks=0;{name}[Function[{{a,b}},(ticks++;InputString["step"];a+Extract[{{b}},{{1}}])],0,{{1}}]"#
        );
        parked(&mut s, &source, "step");
        let value = s.resume_eval_request_with_input("hit").unwrap().value;
        assert_eq!(value, s.lower_text("{0,1}").unwrap(), "{name}");
        assert_eq!(
            s.eval_request("ticks").unwrap().value,
            Expr::small_integer(1),
            "{name}"
        );
    }
}

#[test]
fn alternate_guest_forms_and_a_late_selector_failure_keep_their_results() {
    let mut s = installed();
    for (src, expected) in [
        ("Fold[Plus,0,{1,2}]", "3"),
        ("Fold[Function[#1+#2],0,{1,2}]", "3"),
        ("Map[Function[#+1],{1,2}]", "{2,3}"),
        ("Part[LazyTuples[{1,2},1],2]", "{2}"),
        ("ReplaceAll[1,1->2]", "2"),
        ("ReplaceAll[{1},1->2]", "{2}"),
    ] {
        assert_eq!(
            s.eval_request(src).unwrap().value,
            s.lower_text(expected).unwrap(),
            "{src}"
        );
    }
    let src = "Extract[{4,5},{{1},{3}}]";
    let residual = s.eval_request(src).unwrap();
    assert_eq!(residual.value, s.lower_text(src).unwrap());
    assert_eq!(residual.messages.len(), 1);
    assert_eq!(residual.messages[0].symbol, "Extract");
    assert_eq!(residual.messages[0].tag, "partw");
}

#[test]
fn driver_replacements_distinguish_callback_paths_from_local_paths() {
    let mut s = installed();
    s.eval_request("a=<|k->1|>").unwrap();
    s.install_vm_feedback_driver(|_, _, _, _, _| Err(EvalError::VmError("feedback".into())));
    s.install_vm_cursor_driver(|_, _, _| Err(EvalError::VmError("library".into())));
    s.install_vm_association_driver(|_, _, _, _| Err(EvalError::VmError("association".into())));
    s.install_vm_iterator_preflight(|_, _, _, _| Err(EvalError::VmError("iterator".into())));
    let callbacks = [
        ("FoldList[Plus,0,{1,2}]", "feedback"),
        ("Comap[{Identity},2]", "library"),
        ("AssociateTo[a,k->2]", "association"),
        ("Table[i+j,{i,2},{j,2}]", "iterator"),
    ];
    for (src, driver) in callbacks {
        assert_eq!(
            s.eval_request(src).unwrap_err().error,
            SessionRequestError::Other {
                message: format!("suspension VM: {driver}")
            },
            "{src}"
        );
    }
    // The local option reader and the single iterator bypass those hooks.
    for src in ["Level[{1,2},{1}]", "Table[i,{i,2}]"] {
        assert_eq!(
            s.eval_request(src).unwrap().value,
            s.lower_text("{1,2}").unwrap(),
            "{src}"
        );
    }
    crate::install_core(&mut s);
    for (src, _) in callbacks {
        let result = s.eval_request(src).unwrap();
        assert!(result.messages.is_empty(), "{src}");
        assert_ne!(result.value, s.lower_text(src).unwrap(), "{src}");
    }
}
