//! Commit guards must still hold after callbacks, including earlier entries
//! in a serialized table. A selector's own effects are not speculative.
use super::*;

#[test]
fn table_prefix_cannot_hide_an_unsupported_tag_behind_temporary_protection() {
    let mut s = session(true);
    s.eval_request("t /: keep[t] := 5").unwrap();
    let before = s.eval_request("UpValues[t]").unwrap().value;
    let source = r#"UpValues[t]={
        HoldPattern[early[t,(Protect[t];1)]]:>1,
        HoldPattern[InputString[t]]:>2,
        HoldPattern[late[t,(InputString["unprotect"];Unprotect[t];3)]]:>3}"#;
    let wait = s.eval_request(source).unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("unprotect")
        }
    );
    let failure = s.resume_eval_request_with_input("ok").unwrap_err();
    assert!(
        matches!(failure.error, SessionRequestError::Other {message} if message.contains("unsupported upvalue target"))
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.eval_request("UpValues[t]").unwrap().value, before);
    assert_eq!(s.eval_request("keep[t]").unwrap().value, int(5));
}

#[test]
fn late_protection_and_bad_selector_do_not_publish_the_rhs() {
    for (init, lhs, tag) in [
        (
            "data={1,2}",
            r#"data[[(InputString["slot"];Protect[data];1)]]"#,
            "wrsym",
        ),
        ("data={1,2}", r#"data[[(InputString["slot"];99)]]"#, "partw"),
        (
            "data={1,2}",
            r#"data[[(InputString["slot"];0)]]"#,
            "argform",
        ),
        (
            "data=<|a->1|>",
            r#"data[(InputString["slot"];Protect[data];a)]"#,
            "wrsym",
        ),
    ] {
        let source = format!("{lhs}=(hits=hits+1;8)");
        let mut s = session(true);
        s.eval_request("hits=0").unwrap();
        let before = s.eval_request(init).unwrap();
        let wait = s.eval_request(&source).unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("slot")
            }
        );
        let done = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(done.value, int(8));
        assert_eq!(done.messages.len(), 1, "{done:?}");
        assert_eq!(done.messages[0].tag, tag, "{source} {:?}", done.messages);
        assert_eq!(
            done.messages[0].symbol,
            if tag == "partw" { "Part" } else { "Set" }
        );
        assert_eq!(s.eval_request("data").unwrap().value, before.value);
        assert_eq!(s.eval_request("hits").unwrap().value, int(1));
    }
}

#[cfg(feature = "suspension-vm")]
#[test]
fn association_owner_is_checked_on_both_sides_of_the_read() {
    for (op, symbol, tag) in [
        ("AssociateTo[f[1],b->2]", "AssociateTo", "wrsym"),
        ("KeyDropFrom[f[1],a]", "Set", "write"),
    ] {
        let mut s = session(true);
        s.eval_request(r#"f[1]:=(InputString["read"];Protect[f];<|a->1|>)"#)
            .unwrap();
        let before = s.eval_request("DownValues[f]").unwrap().value;
        let wait = s.eval_request(op).unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("read")
            }
        );
        let done = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(done.messages.len(), 1, "{done:?}");
        assert_eq!(done.messages[0].symbol, symbol);
        assert_eq!(done.messages[0].tag, tag);
        assert_eq!(s.eval_request("DownValues[f]").unwrap().value, before);
        if symbol == "AssociateTo" {
            // Already protected: must not reach another input.
            let blocked = s.eval_request(op).unwrap();
            assert_eq!(blocked.messages, done.messages);
            assert_eq!(blocked.value, s.lower_text(op).unwrap());
        }
    }
}

#[cfg(feature = "suspension-vm")]
#[test]
fn a_changed_outer_hold_plan_stops_before_the_read_or_store() {
    let mut s = session(true);
    s.eval_request(r#"f[1]:=(InputString["forbidden"];<|a->1|>)"#)
        .unwrap();
    let before = s.eval_request("DownValues[f]").unwrap().value;
    let wait = s
        .eval_request(
            r#"AssociateTo[f[(InputString["operand"];SetAttributes[f,HoldFirst];1)],b->2]"#,
        )
        .unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("operand")
        }
    );
    let failed = s.resume_eval_request_with_input("ok").unwrap_err();
    assert!(
        matches!(&failed.error, SessionRequestError::Other{message} if message.contains("stale VM argument preparation for f")),
        "{failed:?}"
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.eval_request("DownValues[f]").unwrap().value, before);
}

#[test]
fn removed_positional_owner_is_rechecked_after_the_last_selector() {
    for vm in [false, true] {
        let mut s = session(vm);
        s.enable_tracing(false);
        s.eval_request("data={{1,2}};alias=data;seen=0").unwrap();
        let mut output = s.eval_request(
            r#"data[[
            (seen=10*seen+2;InputString["outer"];1),
            (seen=10*seen+3;InputString["inner"];Remove[data];2)
        ]] = (seen=10*seen+1;InputString["right"];9)"#,
        );
        for prompt in ["right", "outer", "inner"] {
            let failure = output.unwrap_err();
            assert!(
                matches!(&failure.error, SessionRequestError::InputRequired { request } if request.prompt == prompt),
                "{failure:?}"
            );
            assert!(failure.messages.is_empty());
            output = s.resume_eval_request_with_input("");
        }
        let done = output.unwrap();
        assert_eq!(done.value, int(9));
        assert!(
            matches!(done.messages.as_slice(), [m] if m.symbol=="Set" && m.tag=="argform" && m.text.contains("has been removed")),
            "{:?}",
            done.messages
        );
        let state = s.eval_request("{alias,seen}").unwrap();
        assert_eq!(
            state.value,
            list(vec![list(vec![list(vec![int(1), int(2)])]), int(123)])
        );
        assert!(s.pending_input_request().is_none());
    }
}
