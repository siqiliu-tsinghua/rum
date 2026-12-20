use super::super::*;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;

#[test]
fn key_value_pattern_keeps_duplicate_positions_and_rule_kinds() {
    let mut s = session();
    for (source, expected) in [
        ("MatchQ[{}, System`KeyValuePattern[{}]]", "True"),
        ("MatchQ[{1}, System`KeyValuePattern[{}]]", "False"),
        (
            "MatchQ[{a -> 1}, System`KeyValuePattern[{a -> _, a -> _}]]",
            "False",
        ),
        (
            "MatchQ[{a -> 1, a -> 2}, System`KeyValuePattern[{a -> 2, a -> 1}]]",
            "True",
        ),
        (
            "MatchQ[System`Association[a -> 1, a -> 2], System`KeyValuePattern[a -> 1]]",
            "False",
        ),
        (
            "MatchQ[System`Association[a -> 1, a :> 2], System`KeyValuePattern[a :> 2]]",
            "True",
        ),
        ("MatchQ[{a :> 1}, System`KeyValuePattern[a -> _]]", "False"),
        ("MatchQ[{a -> 1}, System`KeyValuePattern[a :> _]]", "False"),
        (
            r#"MatchQ[{a :> InputString["unused"]}, System`KeyValuePattern[a :> _]]"#,
            "True",
        ),
        (
            "ReplaceList[{a -> 1,a -> 2,a -> 3},
               System`KeyValuePattern[{a -> x_,a -> y_,a -> z_}] :> {x,y,z}]",
            "List[List[1, 2, 3], List[1, 3, 2], List[2, 1, 3], List[2, 3, 1], List[3, 1, 2], List[3, 2, 1]]",
        ),
        (
            "ReplaceList[{a :> 1, a -> 2, a :> 3, a -> 4}, System`KeyValuePattern[{a -> x_, a :> y_}] :> {x,y}]",
            "List[List[2, 1], List[2, 3], List[4, 1], List[4, 3]]",
        ),
        (
            "ReplaceList[System`Association[a -> 1,b -> 2,a -> 3], System`KeyValuePattern[k_ -> v_] :> {k,v}]",
            "List[List[a, 3], List[b, 2]]",
        ),
    ] {
        let done = s.eval_request(source).unwrap();
        assert_eq!(done.value.to_string(), expected, "{source}");
        assert!(done.messages.is_empty(), "{source}");
    }
}

#[test]
fn source_keys_evaluate_before_matching_and_a_declined_key_skips_the_value() {
    let mut s = session();
    let done = s
        .eval_request(
            "log=0; mark[n_] := (log=10*log+n; n);
             choose[n_] := (mark[n]; MatchQ[n,3]);
             record[n_] := (mark[n]; True);
             {Replace[{mark[1] -> 2, mark[3] -> 4, mark[5] -> 6},
                System`KeyValuePattern[k_?choose -> v_?record] :> {k,v}],log}",
        )
        .unwrap();
    assert_eq!(done.value.to_string(), "List[List[3, 4], 135134]");
    assert!(done.messages.is_empty());
}

#[test]
fn key_then_value_guards_retry_in_order_with_fresh_bindings() {
    let mut s = session();
    let done = s
        .eval_request(
            "log=0; record[n_] := (log=10*log+n; True);
             {Replace[{9 :> 8,1 -> 2,3 -> 4,5 -> 6,7 -> 8},
                System`KeyValuePattern[(k_?record) -> (v_?record /; MatchQ[v,4])] :> {k,v}],log}",
        )
        .unwrap();
    assert_eq!(done.value.to_string(), "List[List[3, 4], 1234]");
    assert!(done.messages.is_empty());
}

#[test]
fn key_value_pattern_backtracks_after_later_entry_declines() {
    let mut s = session();
    let done = s
        .eval_request(
            "log=0; record[n_] := (log=10*log+n; True);
             {Replace[{a -> 1,b -> 2,c -> 3},
                System`KeyValuePattern[{k_ -> v_?record, a -> x_, c -> y_}] :> {k,v,x,y}],log}",
        )
        .unwrap();
    assert_eq!(done.value.to_string(), "List[List[b, 2, 1, 3], 12]");
    assert!(done.messages.is_empty());
}

#[test]
fn first_hit_miss_and_delayed_filter_keep_exact_poll_turns() {
    use super::super::probe::exact::observe;
    for (key, expected, turns) in [
        ("1 -> _Integer", "True", 7),
        ("3 -> _Integer", "True", 14),
        ("0 -> _Integer", "False", 14),
        ("1 :> _Integer", "False", 3),
        ("{1 -> _, 2 -> _, 3 -> _}", "True", 14),
    ] {
        let mut s = session();
        let source = format!(
            "MatchQ[System`Association[1 -> 1,2 -> 2,3 -> 3], System`KeyValuePattern[{key}]]"
        );
        let (done, log) = observe(None, None, || s.eval_request(&source).unwrap());
        assert_eq!(done.value, system_expr(expected), "{key}");
        assert_eq!(log.polls, [turns], "{key}");
        let _cancel = s.request_cancel_handle();
        let (done, log) = observe(None, Some(turns - 1), || s.eval_request(&source).unwrap());
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(log.polls, [turns - 1]);
        assert_eq!(
            s.eval_request(&source).unwrap().value,
            system_expr(expected)
        );
    }
}

#[test]
fn failed_suffix_releases_forced_positions_in_later_bitmap_words() {
    let mut s = session();
    // The first choice takes 1, the second is forced to position 65. The
    // third needs 1, so both positions must be released before retrying 2.
    let padding = "3 -> 30,".repeat(63);
    let source = format!(
        "Replace[{{1 -> 10,2 -> 20,{padding}4 :> 40}},
         System`KeyValuePattern[{{x_ -> _, 4 :> y_, 1 -> z_}}] :> {{x,y,z}}]"
    );
    let done = s.eval_request(&source).unwrap();
    assert_eq!(done.value.to_string(), "List[2, 40, 10]");
    assert!(done.messages.is_empty());
}

#[test]
fn key_value_pattern_resumes_key_value_and_later_guard_without_replay() {
    let mut s = session();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = s.eval_request(
        r#"log=0; key[n_] := (log=10*log+n; MatchQ[InputString["key"],"yes"]);
            val[n_] := (log=10*log+n; MatchQ[InputString["value"],"yes"]);
            {Replace[{1 -> 2,3 -> 4},
                System`KeyValuePattern[{k_?key -> v_?val, m_ -> (w_ /; MatchQ[InputString["guard"],"yes"])}]
                :> {k,v,m,w}], log}"#,
    );
    for (prompt, answer) in [
        ("key", "yes"),
        ("value", "yes"),
        ("guard", "no"),
        ("key", "yes"),
        ("value", "yes"),
        ("guard", "yes"),
    ] {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new(prompt),
            }
        );
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(done.value.to_string(), "List[List[3, 4, 1, 2], 1234]");
    assert!(done.messages.is_empty());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}

#[test]
fn collected_keys_restore_the_outer_suffix_and_nested_alternatives_after_resume() {
    let mut s = session();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let mut result = s.eval_request(
        r#"ReplaceList[f[{1 -> 2,3 -> 4}, 9],
               f[System`KeyValuePattern[{k_ -> (v_ | v_Integer), m_ -> w_}],
                 (z_ /; MatchQ[InputString["suffix"],"yes"])] :> {k,v,m,w,z}]"#,
    );
    for answer in ["no", "yes", "yes", "yes"] {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("suffix"),
            }
        );
        s.assert_maintained_memory_accounting();
        result = s.resume_eval_request_with_input(answer);
    }
    let done = result.unwrap();
    assert_eq!(
        done.value.to_string(),
        "List[List[1, 2, 3, 4, 9], List[3, 4, 1, 2, 9], List[3, 4, 1, 2, 9]]"
    );
    assert!(done.messages.is_empty());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
}

#[test]
fn cancelling_a_suspended_key_retry_releases_its_roots() {
    let mut s = session();
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    s.eval_request("hits=0; result=old").unwrap();
    let request = s.accept_cancellable_request().unwrap();
    let cancel = request.cancel_handle();
    let mut result = s.eval_accepted_request(
        request,
        r#"result=Replace[{a->1,a->2,a->3},
           System`KeyValuePattern[a -> (v_ /; (hits=hits+1; MatchQ[InputString["choose"],"yes"]))] :> v]"#,
    );
    for answer in ["no", "yes"] {
        assert_eq!(
            result.unwrap_err().error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("choose"),
            }
        );
        s.assert_maintained_memory_accounting();
        if answer == "yes" {
            cancel.cancel();
        }
        result = s.resume_eval_request_with_input(answer);
    }
    assert_eq!(
        result.unwrap().termination,
        Some(EvalTerminationReason::Cancelled)
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
    assert_eq!(
        s.eval_request("{hits,result}").unwrap().value.to_string(),
        "List[2, old]"
    );
}
