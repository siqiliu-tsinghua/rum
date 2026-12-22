//! Saved, already-prepared native handlers remain callable after replacement.
//! Run each phase through the public request queue and the raw function ABI.
use rum_core::{Expr, SharedArgs};
use rum_runtime::{
    BuiltinSpec, RuntimeInputRequest, Session, SessionRequestError,
    kernel_api::MemoryGrowthContract,
};

fn session() -> Session {
    let mut s = Session::new();
    rum_stdlib::install_core(&mut s);
    s
}

fn binding(s: &Session, name: &str) -> BuiltinSpec {
    *s.registered_builtin_specs()
        .find(|spec| spec.name == name)
        .unwrap()
}

fn arguments(s: &Session, args: &str) -> SharedArgs {
    let Expr::Call { args, .. } = s.lower_text(&format!("f[{args}]")).unwrap() else {
        panic!("argument list")
    };
    args
}

// Each tick is visible before the wait. Two separate callbacks and the
// post-state expose a skipped answer, a replay, or a resumed ordinary suffix.
fn cases() -> Vec<(&'static str, String, &'static str)> {
    let step = r#"Function[{a,b},(ticks=ticks+1;InputString["step"];a+b)]"#;
    let unary = r#"Function[x,(ticks=ticks+1;InputString["step"];x+1)]"#;
    let test = r#"Function[x,(ticks=ticks+1;InputString["step"];x<1)]"#;
    vec![
        ("Fold",format!("{step},0,{{1,2}}"),"3"),
        ("FoldList",format!("{step},0,{{1,2}}"),"{0,1,3}"),
        ("FoldPair",r#"Function[{a,b},(ticks=ticks+1;InputString["step"];{a+b,a+b})],0,{1,2}"#.into(),"3"),
        ("FoldWhile",format!("{step},0,{{1,2}},Function[True]"),"3"),
        ("SequenceFold",format!("{step},{{0}},{{1,2}}"),"3"),
        ("SequenceFoldList",format!("{step},{{0}},{{1,2}}"),"{0,1,3}"),
        ("Nest",format!("{unary},0,2"),"2"),
        ("NestList",format!("{unary},0,2"),"{0,1,2}"),
        ("FixedPoint",format!("{unary},0,2"),"2"),
        ("FixedPointList",format!("{unary},0,2"),"{0,1,2}"),
        ("NestWhile",format!("{unary},0,Function[True],1,2"),"2"),
        ("NestWhileList",format!("{unary},0,Function[True],1,2"),"{0,1,2}"),
        ("NestWhile",format!("Function[x,x+1],0,{test}"),"1"),
        ("NestWhileList",format!("Function[x,x+1],0,{test}"),"{0,1}"),
        ("FoldPair",r#"Function[{a,b},{a+b,a+b}],0,{1,2},Function[x,(ticks=ticks+1;InputString["step"];x)]"#.into(),"{3,3}"),
        ("FoldPair",r#"Function[{a,b},(ticks=ticks+1;InputString["step"];{a+b,a+b})],0,{1},Function[x,(ticks=ticks+1;InputString["step"];x)]"#.into(),"{1,1}"),
        ("FoldWhile",r#"Plus,0,{1,2},Function[x,(ticks=ticks+1;InputString["step"];True)]"#.into(),"3"),
        ("FoldWhile",format!("{step},0,{{1}},Function[x,(ticks=ticks+1;InputString[\"step\"];False)]"),"1"),
        ("FoldWhile",r#"Function[{a,b},(If[b>1,ticks=ticks+1;InputString["step"]];a+b)],0,{1,2,3},Function[False],1,2"#.into(),"6"),
    ]
}

#[test]
fn saved_handlers_use_prepared_operands_after_replacement() {
    for (name, args, want) in cases() {
        let mut s = session();
        let original = binding(&s, name);
        let saved = original.handler.unwrap();
        s.register_builtin(BuiltinSpec::ordinary(
            original.name,
            "replacement",
            |_, _, _| Ok(Expr::small_integer(91)),
            MemoryGrowthContract::Incremental,
        ));
        assert_eq!(
            s.eval_request(&format!("{name}[]")).unwrap().value,
            Expr::small_integer(91)
        );
        s.eval_request("ticks=0").unwrap();
        s.queue_input_response("one");
        s.queue_input_response("two");
        let args = arguments(&s, &args);
        let actual = saved(&mut s, &Expr::system_symbol(name), &args).unwrap();
        assert_eq!(actual, s.lower_text(want).unwrap(), "{name} {args:?}");
        assert_eq!(
            s.eval_request("ticks").unwrap().value,
            Expr::small_integer(2)
        );
        let next = s.eval_request("InputString[\"sentinel\"]").unwrap_err();
        assert_eq!(
            next.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("sentinel")
            }
        );
        s.request_cancel_handle().cancel();
        s.finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
enum Route {
    Guest,
    Alias,
    Replacement,
}

#[test]
fn feedback_inlets_keep_both_waits_and_abandon_at_either_boundary() {
    for (name, args, want) in cases() {
        for route in [Route::Guest, Route::Alias, Route::Replacement] {
            for stop in 0..=2 {
                let mut s = session();
                let spec = binding(&s, name);
                let invoked = match route {
                    Route::Guest => name,
                    Route::Alias | Route::Replacement => {
                        let entry = if matches!(route, Route::Alias) {
                            "SavedFeedback"
                        } else {
                            name
                        };
                        s.register_builtin(BuiltinSpec::ordinary(
                            entry,
                            "saved handler",
                            spec.handler.unwrap(),
                            MemoryGrowthContract::Incremental,
                        ));
                        entry
                    }
                };
                let source = format!("ticks=0;tail=0;v={invoked}[{args}];tail=1;v");
                let mut pending = s.eval_request(&source);
                for index in 0..2 {
                    let wait = pending.unwrap_err();
                    assert_eq!(
                        wait.error,
                        SessionRequestError::InputRequired {
                            request: RuntimeInputRequest::new("step")
                        },
                        "{route:?} {source}"
                    );
                    if index == stop {
                        s.request_cancel_handle().cancel();
                        s.finish_cancelled_pending_evaluation_request()
                            .unwrap()
                            .unwrap();
                        assert_eq!(
                            s.eval_request("{ticks,tail}").unwrap().value,
                            s.lower_text(&format!("{{{},0}}", index + 1)).unwrap(),
                            "{route:?} {source}"
                        );
                        break;
                    }
                    pending = s.resume_eval_request_with_input("answer");
                    if index == 1 {
                        let done = pending
                            .as_ref()
                            .unwrap_or_else(|e| panic!("{route:?} {source}: {e:?}"));
                        assert_eq!(
                            done.value,
                            s.lower_text(want).unwrap(),
                            "{route:?} {source}"
                        );
                        assert!(
                            done.prints.is_empty() && done.messages.is_empty(),
                            "{route:?} {source}"
                        );
                        assert_eq!(
                            s.eval_request("{ticks,tail}").unwrap().value,
                            s.lower_text("{2,1}").unwrap()
                        );
                    }
                }
                assert!(s.pending_input_request().is_none());
            }
        }
    }
}

#[test]
fn raw_residuals_retain_the_supplied_head_only_for_the_original_head_aware_calls() {
    let mut s = session();
    for (name, args, expected) in [
        ("Fold", "Plus,3", "Fold"),
        ("FoldList", "Plus,{}", "FoldList"),
        ("FoldPair", "Plus,0,{1}", "Alias"),
        ("FoldWhile", "Plus,3,True", "Alias"),
        ("SequenceFold", "Plus,{0},3", "Alias"),
        ("SequenceFoldList", "Plus,3,{}", "Alias"),
    ] {
        let saved = binding(&s, name).handler.unwrap();
        let args = arguments(&s, args);
        let value = saved(&mut s, &Expr::symbol("Alias"), &args).unwrap();
        let expected = if expected == "Alias" {
            Expr::symbol(expected)
        } else {
            Expr::system_symbol(expected)
        };
        assert_eq!(value, Expr::call_with_shared_args(expected, args), "{name}");
    }
}

#[test]
fn saved_pair_normalizes_the_step_but_preserves_the_projector_result() {
    let source = r#"SavedPair[Function[{a,b},(InputString["step"];pair[a,b])],
        1,{2},Function[p,(InputString["project"];shown[p,99])]]"#;
    for queued in [true, false] {
        let mut s = session();
        let spec = binding(&s, "FoldPair");
        s.register_builtin(BuiltinSpec::ordinary(
            "SavedPair",
            "saved pair",
            spec.handler.unwrap(),
            spec.memory_growth,
        ));
        if queued {
            s.queue_input_response("one");
            s.queue_input_response("two");
        }
        let mut result = s.eval_request(source);
        if !queued {
            for (prompt, answer) in [("step", "one"), ("project", "two")] {
                assert_eq!(
                    result.unwrap_err().error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new(prompt)
                    }
                );
                result = s.resume_eval_request_with_input(answer);
            }
        }
        assert_eq!(
            result.unwrap().value,
            s.lower_text("shown[{1,2},99]").unwrap()
        );
        assert!(s.pending_input_request().is_none());
    }
}
