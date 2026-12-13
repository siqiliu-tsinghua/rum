use crate::install_core;
use rum_core::Expr;
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};

fn vm() -> Session {
    let mut s = Session::new_suspension_vm();
    install_core(&mut s);
    s
}

#[test]
fn installed_constant_heads_are_values_and_hold_form_does_not_execute_them() {
    let mut s = vm();
    let source = r#"HoldForm[DigitCharacters[Print["hidden"]]]"#;
    let held = s.eval_request(source).unwrap();
    assert!(held.prints.is_empty());
    assert_eq!(held.value, s.lower_text(source).unwrap());
    let active = s.eval_request("DigitCharacters[Sequence[1+1,3]]").unwrap();
    assert_eq!(
        active.value,
        Expr::call(
            Expr::string("0123456789"),
            vec![Expr::small_integer(2), Expr::small_integer(3)]
        )
    );
}

#[test]
fn a_scalar_ownvalue_restores_unconsumed_wrappers_without_running_them() {
    let mut s = vm();
    for (source, head) in [
        (
            "DigitCharacters[Unevaluated[InputString[]],Sequence[1,2]]",
            Expr::string("0123456789"),
        ),
        (
            "Unprotect[HoldForm]; HoldForm:=42; HoldForm[Unevaluated[InputString[]],Unevaluated[Sequence[1,2]]]",
            Expr::small_integer(42),
        ),
    ] {
        let result = s.eval_request(source).unwrap();
        assert_eq!(
            result.value,
            Expr::call(
                head,
                vec![
                    s.lower_text("Unevaluated[InputString[]]").unwrap(),
                    Expr::small_integer(1),
                    Expr::small_integer(2)
                ]
            )
        );
        assert!(s.pending_input_request().is_none());
    }
}

#[test]
fn compound_hold_escapes_finish_before_the_held_sequence_starts() {
    for cancel in [false, true] {
        let mut s = vm();
        let wait = s.eval_request(r#"Print[1]; Evaluate[Sequence[Print[2],InputString["prepare"]]]; InputString["run"]; suffix=3"#).unwrap_err();
        assert!(
            matches!(wait.error, SessionRequestError::InputRequired{request} if request.prompt=="prepare")
        );
        assert_eq!(wait.prints, ["2"]);
        let next = s.resume_eval_request_with_input("ready").unwrap_err();
        assert!(
            matches!(next.error, SessionRequestError::InputRequired{request} if request.prompt=="run")
        );
        assert_eq!(next.prints, ["2", "1"]);
        if cancel {
            s.request_cancel_handle().cancel();
        }
        let done = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(done.prints, ["2", "1"]);
        let suffix = s.eval_request("suffix").unwrap().value;
        if cancel {
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            assert_eq!(suffix, Expr::symbol("suffix"));
        } else {
            assert_eq!(done.value, Expr::small_integer(3));
            assert_eq!(suffix, done.value);
        }
    }
}

#[test]
fn scalar_data_does_not_grant_a_feedback_callback() {
    let mut s = vm();
    assert_eq!(
        s.eval_request("Fold[42,0,{}]").unwrap().value,
        Expr::small_integer(0)
    );
    for source in ["Fold[42,0,{1}]", "Select[{1},DigitCharacters]"] {
        let failure = s.eval_request(source).unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::Other{message} if message.contains("unsupported computed head")),
            "{source}"
        );
        assert!(s.pending_input_request().is_none());
    }
}

#[test]
fn pattern_syntax_and_ordinary_data_have_different_active_children() {
    let mut s = vm();
    let result = s.eval_request(r#"x=7; {Pattern[x,Blank[]],HoldPattern[Pattern[x,Blank[]]], x_ :> x, MatchQ[f[7,2],f[_,(Print["active"];1+1)]],MatchQ[7,Blank[InputString["opaque"]]]}"#).unwrap();
    assert_eq!(result.prints, ["active"]);
    assert_eq!(
        result.value,
        s.lower_text("{Pattern[7,Blank[]],HoldPattern[Pattern[x,Blank[]]],x_ :> x,True,False}")
            .unwrap()
    );
}

#[test]
fn an_outer_matcher_wrapper_exposes_active_syntax_but_not_nested_holds() {
    let mut s = vm();
    let result = s.eval_request(r#"x=3; {MatchQ[3,HoldPattern[x]],MatchQ[3,HoldPattern[1+2]],MatchQ[Hold[Print[1]],HoldPattern[Hold[Print[1]]]],MatchQ[Hold[2],Hold[HoldPattern[1+1]]]}"#).unwrap();
    assert!(result.prints.is_empty());
    assert_eq!(
        result.value,
        s.lower_text("{True,True,True,False}").unwrap()
    );
}

#[test]
fn extract_revisits_its_wrapper_after_a_negative_selector_wait() {
    let mut s = vm();
    let first = s
        .eval_request(
            r#"wrap[x_]:={x,InputString["result"]}; Extract[{3,5},{Input["position"]},wrap]"#,
        )
        .unwrap_err();
    assert!(
        matches!(first.error,SessionRequestError::InputRequired{request} if request.prompt=="position")
    );
    let second = s.resume_eval_request_with_input("-1").unwrap_err();
    assert!(
        matches!(second.error,SessionRequestError::InputRequired{request} if request.prompt=="result")
    );
    let done = s.resume_eval_request_with_input("ok").unwrap();
    assert!(done.messages.is_empty());
    assert_eq!(done.value, s.lower_text(r#"{5,"ok"}"#).unwrap());
}

#[test]
fn lazy_part_tail_returns_to_the_original_operand_and_cancels_without_replay() {
    for cancel in [false, true] {
        let mut s = vm();
        let first = s.eval_request(r#"{Part[LazyTable[(Print["pull"];InputString["leaf"]),{i,1}],1],InputString["caller"],suffix=3}"#).unwrap_err();
        assert!(
            matches!(first.error,SessionRequestError::InputRequired{request} if request.prompt=="leaf")
        );
        assert_eq!(first.prints, ["pull"]);
        let second = s.resume_eval_request_with_input("one").unwrap_err();
        assert!(
            matches!(second.error,SessionRequestError::InputRequired{request} if request.prompt=="caller")
        );
        if cancel {
            s.request_cancel_handle().cancel();
        }
        let result = s.resume_eval_request_with_input("two").unwrap();
        assert_eq!(result.prints, ["pull"]);
        if cancel {
            assert_eq!(result.termination, Some(EvalTerminationReason::Cancelled));
            assert_eq!(
                s.eval_request("suffix").unwrap().value,
                Expr::symbol("suffix")
            );
        } else {
            assert_eq!(result.value, s.lower_text(r#"{"one","two",3}"#).unwrap());
        }
        assert!(s.pending_input_request().is_none());
    }
}

#[test]
fn qualified_and_redirected_heads_keep_guest_data_and_wrapper_provenance() {
    let mut s = vm();
    for (source, expected) in [
        (
            "Other`HoldForm[Unevaluated[x=7],1+2]",
            "Other`HoldForm[Unevaluated[x=7],3]",
        ),
        ("x", "x"),
        (
            "f=System`NewData; f[Sequence[2,3],1+2]",
            "System`NewData[2,3,3]",
        ),
        ("Unprotect[HoldForm]; HoldForm:=42; HoldForm[x=3]", "42[3]"),
        ("x", "3"),
    ] {
        let result = s.eval_request(source).unwrap();
        assert!(
            result.messages.is_empty(),
            "{source}: {:?}",
            result.messages
        );
        assert_eq!(result.value, s.lower_text(expected).unwrap(), "{source}");
    }
}

#[test]
fn list_normalizes_literals_and_prepares_effectful_items_under_live_attributes() {
    for (source, expected) in [
        ("SetAttributes[List, Orderless]; {3,2,1}", "{1,2,3}"),
        ("SetAttributes[List, Orderless]; {3,2,1+1}", "{2,2,3}"),
        (
            "SetAttributes[List,HoldAll]; {Factorial[x=1],x}",
            "{Factorial[x=1],x}",
        ),
        (
            "SetAttributes[List, HoldAll]; {x=1,Evaluate[2+2],Sequence[a,b]}",
            "{x=1,4,a,b}",
        ),
    ] {
        let mut s = vm();
        s.eval_request("Unprotect[List]").unwrap();
        let result = s.eval_request(source).unwrap();
        assert!(
            result.messages.is_empty(),
            "{source}: {:?}",
            result.messages
        );
        assert_eq!(result.value, s.lower_text(expected).unwrap(), "{source}");
        assert_eq!(s.eval_request("x").unwrap().value, Expr::symbol("x"));
    }
}

#[test]
fn a_guarded_build_restores_only_on_miss_after_a_real_wait() {
    let mut s = vm();
    s.eval_request(r#"Unprotect[HoldForm]; HoldForm[x_] /; InputString["guard"]=="yes" := InputString["body"]"#).unwrap();
    for accept in [false, true] {
        let first = s.eval_request("HoldForm[Unevaluated[v=1]]").unwrap_err();
        assert!(
            matches!(first.error,SessionRequestError::InputRequired{request} if request.prompt=="guard")
        );
        if accept {
            let second = s.resume_eval_request_with_input("yes").unwrap_err();
            assert!(
                matches!(second.error,SessionRequestError::InputRequired{request} if request.prompt=="body")
            );
            assert_eq!(
                s.resume_eval_request_with_input("ok").unwrap().value,
                Expr::string("ok")
            );
        } else {
            assert_eq!(
                s.resume_eval_request_with_input("no").unwrap().value,
                s.lower_text("HoldForm[Unevaluated[v=1]]").unwrap()
            );
        }
        assert_eq!(s.eval_request("v").unwrap().value, Expr::symbol("v"));
    }
}

#[test]
fn selector_and_xml_leaves_do_not_run_ahead_of_upvalues() {
    for call in ["Part[t,1]", "Extract[t,{1}]", "FromXml[t]", "ToXml[t]"] {
        let mut s = vm();
        let source = format!(r#"TagSetDelayed[t,{call},InputString["tag"]]; {call}"#);
        let wait = s.eval_request(&source).unwrap_err();
        assert!(
            matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt=="tag"),
            "{call}"
        );
        let result = s.resume_eval_request_with_input("tagged").unwrap();
        assert!(result.messages.is_empty(), "{call}: {:?}", result.messages);
        assert_eq!(result.value, Expr::string("tagged"));
    }
}

#[test]
fn selectors_and_xml_require_the_real_installed_binding() {
    let mut s = Session::new_suspension_vm();
    let xml = r#"System`FromXml["<n/>"]"#;
    assert_eq!(
        s.eval_request(xml).unwrap().value,
        s.lower_text(xml).unwrap()
    );
    install_core(&mut s);
    let tree = s.eval_request(xml).unwrap().value;
    assert_eq!(
        tree,
        s.lower_text(r#"XmlElement["n",Association[],{}]"#).unwrap()
    );
    for (source, symbol, tag) in [
        ("Part[]", "Part", "argm"),
        ("Extract[]", "Extract", "argt"),
        ("FromXml[]", "FromXml", "xml"),
        ("ToXml[]", "ToXml", "xml"),
    ] {
        let invalid = s.eval_request(source).unwrap();
        assert_eq!(invalid.messages.len(), 1);
        let message = &invalid.messages[0];
        assert_eq!(
            (message.symbol.as_str(), message.tag.as_str()),
            (symbol, tag)
        );
    }
}
