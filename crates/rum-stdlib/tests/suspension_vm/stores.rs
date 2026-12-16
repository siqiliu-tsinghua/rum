//! A prepare/read/commit interval has two visible prefixes and no tentative
//! definition. Inspect the actual session at each prompt, not a replay.
use super::*;
use rum_runtime::EvalTerminationReason;

#[path = "stores/commit.rs"]
mod commit;

#[derive(Clone, Copy)]
enum Run {
    Queued,
    Stepped,
    Wake,
    Cancel(usize),
    Abandon,
}

struct Interval<'a> {
    setup: &'a str,
    source: &'a str,
    answer: &'a str,
    post: &'a str,
    committed: &'a str,
}

impl Interval<'_> {
    fn check(&self) {
        let direct = self.run(false, Run::Queued);
        let wake = self.run(false, Run::Wake);
        assert_eq!(wake.0, direct.0, "{}", self.source);
        assert_eq!(self.run(true, Run::Queued), direct, "{}", self.source);
        assert_eq!(self.run(true, Run::Stepped), direct, "{}", self.source);
        assert_eq!(self.run(true, Run::Wake), wake, "{}", self.source);
        assert_eq!(
            self.run(true, Run::Abandon),
            self.run(false, Run::Abandon),
            "{}",
            self.source
        );
        for stop in [1, 2] {
            assert_eq!(
                self.run(true, Run::Cancel(stop)),
                self.run(false, Run::Cancel(stop)),
                "{}",
                self.source
            );
        }
    }

    fn run(
        &self,
        breakpoint: bool,
        mode: Run,
    ) -> (SessionEvalResponse, Vec<SessionRequestFailure>) {
        let mut s = delivery(breakpoint);
        let init = s.eval_request(self.setup).unwrap();
        assert!(
            init.messages.is_empty() && init.prints.is_empty(),
            "{init:?}"
        );
        let before = s.snapshot_definitions_source().unwrap();
        let queued = matches!(mode, Run::Queued | Run::Stepped);
        if queued {
            s.queue_input_response("12");
            s.queue_input_response("8");
        }
        if matches!(mode, Run::Stepped) {
            s.breakpoint = false;
            s.vm_pause_handle().unwrap().request_pause();
        }
        let mut result = s.eval_request(self.source);
        let mut waits = Vec::new();
        if matches!(mode, Run::Stepped) {
            let mut count = 0;
            while matches!(&result, Err(wait) if wait.error == SessionRequestError::Paused) {
                count += 1;
                assert!(count < 1000, "{}", self.source);
                result = s.resume_paused_vm_request(true);
            }
            assert!(count > 1);
        } else if !queued {
            for (prompt, reply) in [("first", "12"), ("second", "8")] {
                let wait = result.expect_err("missing real input boundary");
                let request = RuntimeInputRequest::new(prompt);
                assert_eq!(
                    wait.error,
                    SessionRequestError::InputRequired {
                        request: request.clone()
                    },
                    "{}",
                    self.source
                );
                assert_eq!(s.pending_input_request(), Some(&request));
                assert_eq!(wait.prints, ["1", "2"][..=waits.len()]);
                assert!(wait.messages.is_empty());
                assert_eq!(
                    s.snapshot_definitions_source().unwrap(),
                    before,
                    "published at {prompt}"
                );
                waits.push(wait);
                if matches!(mode, Run::Abandon) && waits.len() == 2 {
                    s.request_cancel_handle().cancel();
                    result = Ok(s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap());
                    break;
                }
                if matches!(mode, Run::Cancel(n) if n == waits.len()) {
                    s.request_cancel_handle().cancel();
                    result = s.resume_eval_request_with_input("cancelled");
                    break;
                }
                result = s.resume_eval_request_with_input(reply);
            }
        }
        let done = result.unwrap();
        assert!(s.pending_input_request().is_none());
        for wait in &waits {
            assert!(done.trace.starts_with(&wait.trace));
        }
        if matches!(mode, Run::Cancel(_) | Run::Abandon) {
            let n = waits.len();
            assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            assert_eq!(done.prints, ["1", "2"][..n]);
            assert_eq!(done.messages.len(), 1);
            assert_eq!(done.messages[0].tag, "cancel");
            assert_eq!(
                s.snapshot_definitions_source().unwrap(),
                before,
                "committed on cancellation"
            );
        } else {
            assert!(
                done.termination.is_none() && done.messages.is_empty(),
                "{done:?}"
            );
            assert_eq!(done.prints, ["1", "2"]);
            assert_eq!(
                done.value,
                s.lower_text(self.answer).unwrap(),
                "{}",
                self.source
            );
            let post = s.eval_request(self.post).unwrap();
            assert_eq!(
                post.value,
                s.lower_text(self.committed).unwrap(),
                "{}",
                self.post
            );
            assert!(post.messages.is_empty() && post.prints.is_empty());
        }
        no_scope(&mut s);
        let last = s.eval_request(r#"InputString["end"]"#).unwrap_err();
        assert_eq!(
            last.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("end")
            }
        );
        s.request_cancel_handle().cancel();
        assert!(
            s.finish_cancelled_pending_evaluation_request()
                .unwrap()
                .is_some()
        );
        assert!(s.pending_input_request().is_none());
        (done, waits)
    }
}

fn no_scope(s: &mut Session) {
    let call = "OptionValue[enabled]";
    let outside = s.eval_request(call).unwrap();
    assert_eq!(outside.value, s.lower_text(call).unwrap());
    assert_eq!(outside.messages.len(), 1);
    assert_eq!(outside.messages[0].symbol, "OptionValue");
}

#[test]
fn delayed_pattern_publishes_after_the_last_active_child_and_keeps_the_rhs_held() {
    Interval {
        setup: "body=0",
        source: r#"f[x__, (Print[1];InputString["first"]), (Print[2];InputString["second"])] := (body=body+1;pack[x])"#,
        answer: "Null",
        post: r#"{body,f[3,4,"12","8"],body,Length[DownValues[f]]}"#,
        committed: "{0,pack[3,4],1,1}",
    }.check();
}

#[test]
fn part_selector_prefix_and_immediate_rhs_are_not_replayed() {
    Interval {
        setup: "data={{1,2},{3,4}}",
        source: r#"data[[(Print[1];InputString["first"];1),(Print[2];InputString["second"];2)]]=9"#,
        answer: "9",
        post: "data",
        committed: "{{1,9},{3,4}}",
    }
    .check();
    Interval {
        setup: "data={1,2}",
        source: r#"data[[(Print[2];InputString["second"];2)]]=(Print[1];InputString["first"])"#,
        answer: r#""12""#,
        post: "data",
        committed: r#"{1,"12"}"#,
    }
    .check();
}

#[test]
fn nested_tagged_store_is_atomic_and_beats_subvalues() {
    Interval {
        setup: "f[0][a_,b_,c_]:=99",
        source: r#"TagSet[t,f[0][t,k_,(Print[2];InputString["second"])],(Print[1];InputString["first"])]"#,
        answer: r#""12""#,
        post: r#"{f[0][t,5,"8"],f[0][other,5,"8"],Length[UpValues[t]]}"#,
        committed: r#"{"12",99,1}"#,
    }.check();
}

#[test]
fn guarded_options_are_scoped_per_candidate_and_selected_rhs() {
    Interval {
        setup: r#"Options[calc]={enabled->False}; calc[x_,OptionsPattern[]] := {x,OptionValue[enabled],(Print[2];InputString["second"])} /; (Print[1];InputString["first"]==="12" && OptionValue[enabled]); calc[x_,OptionsPattern[]]:=0"#,
        source: "calc[3,enabled->True]",
        answer: r#"{3,True,"8"}"#,
        post: "OptionValue[calc,enabled]",
        committed: "False",
    }.check();
}

#[test]
fn prepared_pattern_parent_consumes_the_child_once() {
    Interval {
        setup: r#"p[x_,y_]:=(Print[2];InputString["second"];h[x])"#,
        source: r#"MatchQ[h["12"],p[(Print[1];InputString["first"]),_]]"#,
        answer: "True",
        post: "Length[DownValues[p]]",
        committed: "1",
    }
    .check();
}

#[test]
fn orderless_retry_discards_the_declining_binding() {
    Interval {
        setup: "SetAttributes[u,Orderless]",
        source: r#"u[1,2] /. u[(x_ /; If[x===1,(Print[1];InputString["first"]==="no"),(Print[2];InputString["second"]==="8")]),y_] :> pair[x,y]"#,
        answer: "pair[2,1]",
        post: "{x,y}",
        committed: "{x,y}",
    }.check();
}

#[test]
fn late_guard_decline_and_throw_both_unwind_the_option_scope() {
    for (exit, answer) in [
        ("False", "fallback[3,True]"),
        ("Throw[OptionValue[enabled]]", "True"),
    ] {
        Interval {
            setup: &format!(r#"Options[choose]={{enabled->False}}; choose[x_,OptionsPattern[]]:=Condition[Condition[99,(Print[1];InputString["first"];OptionValue[enabled])],(Print[2];InputString["second"];{exit})]; choose[x_,OptionsPattern[]]:=fallback[x,OptionValue[enabled]]"#),
            source: "Catch[choose[3,enabled->True]]",
            answer,
            post: "OptionValue[choose,enabled]",
            committed: "False",
        }.check();
    }
}

#[test]
fn implicit_default_guard_decline_resumes_the_captured_lookup() {
    Interval {
        setup: r#"Default[f,1]:=42 /; (Print[1];InputString["first"]==="no"); Default[f]:=(Print[2];InputString["second"]); f[x_.]:=found[x]"#,
        source: "f[]",
        answer: r#"found["8"]"#,
        post: "f[7]",
        committed: "found[7]",
    }.check();
}

#[test]
fn path_update_consumes_all_inputs_before_touching_the_session() {
    Interval {
        setup: r#"$Path={"old"}"#,
        source: r#"$Path={(Print[1];InputString["first"]),(Print[2];InputString["second"])}"#,
        answer: r#"{"12","8"}"#,
        post: "$Path",
        committed: r#"{"12","8"}"#,
    }
    .check();
}

#[test]
fn selector_key_and_compound_update_are_not_replayed() {
    Interval {
        setup: r#"data=<|"8"->1|>"#,
        source: r#"data[(Print[2];InputString["second"])]=(Print[1];InputString["first"])"#,
        answer: r#""12""#,
        post: r#"data["8"]"#,
        committed: r#""12""#,
    }
    .check();
    Interval {
        setup: "data={{1},{2}}",
        source: r#"AppendTo[data[[(Print[2];InputString["second"];2)]],(Print[1];InputString["first"])]"#,
        answer: r#"{2,"12"}"#,
        post: "data",
        committed: r#"{{1},{2,"12"}}"#,
    }.check();
}

#[test]
fn stored_tag_does_not_intercept_a_literal_constructor() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let done = s
            .eval_request("TagSetDelayed[t,Function[t],7];{Length[UpValues[t]],Function[t]}")
            .unwrap();
        assert!(done.messages.is_empty());
        assert_eq!(done.value, s.lower_text("{1,Function[t]}").unwrap());
    }
}

#[test]
fn late_invalid_upvalue_table_entry_cannot_replace_or_extend_the_owner() {
    let mut s = session();
    s.eval_request("t /: keep[t] := 5").unwrap();
    let before = s.snapshot_definitions_source().unwrap();
    let source = r#"UpValues[t]={HoldPattern[replace[t,InputString["slot"]]]:>8,HoldPattern[InputString[t]]:>9}"#;
    let wait = s.eval_request(source).unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("slot")
        }
    );
    assert_eq!(s.snapshot_definitions_source().unwrap(), before);
    let error = s.resume_eval_request_with_input("in").unwrap_err();
    assert!(
        matches!(error.error, SessionRequestError::Other {message} if message.contains("unsupported upvalue target"))
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.snapshot_definitions_source().unwrap(), before);
    assert_eq!(s.eval_request("keep[t]").unwrap().value, int(5));
}

#[test]
fn association_mutation_keeps_the_prepared_owner_through_a_suspended_read() {
    for (source, value) in [
        (
            r#"AssociateTo[c->3][f[0][(Print[1];InputString["first"])]]"#,
            "<|a->1,b->2,c->3|>",
        ),
        (
            r#"KeyDropFrom[f[0][(Print[1];InputString["first"])],b]"#,
            "<|a->1|>",
        ),
    ] {
        Interval {
            setup: r#"f[0]["12"] := (Print[2];InputString["second"];<|a->1,b->2|>)"#,
            source,
            answer: value,
            post: r#"f[0]["12"]"#,
            committed: value,
        }
        .check();
    }
}

#[path = "stores/returns.rs"]
mod returns;
