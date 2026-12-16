use super::*;
use rum_runtime::EvalTerminationReason;

#[test]
fn iteration_exits_and_demand_boundaries_keep_guest_order() {
    for (source, wanted) in [
        (
            "i=99;n=0;Do[If[i==2,Continue[]];If[i==4,Break[]];n+=i,{i,6}];{i,n}",
            "List[99, 4]",
        ),
        (
            "n=0;For[i=0,i<8,i++,If[i==1,Continue[]];If[i==4,Break[]];n+=i];{i,n}",
            "List[4, 5]",
        ),
        (
            "n=0;Until[True,n++;Continue[]];{n, While[False],For[Null,False,Null]}",
            "List[1, Null, Null]",
        ),
        (
            "{Table[i,{i,4,0,-2}], Table[i,{i,{a,b}}], Sum[i,{i,0}], Product[i,{i,0}]}",
            "List[List[4, 2, 0], List[a, b], 0, 1]",
        ),
        (
            "{Sum[a i,{i,3}],Product[a,{i,3}],Sum[{i,1},{i,2}]}",
            "List[Times[6, a], Power[a, 3], List[3, 2]]",
        ),
        (
            "n=0; t=LazyTable[n++;i,{i,3}];{n,Take[t,0],First[t],Take[t,UpTo[2]],n}",
            "List[0, List[], 1, List[1, 2], 3]",
        ),
        (
            "{First[LazyTake[LazyRange[],0],fallback],Normal[LazyTable[i,{i,2,1}]]}",
            "List[fallback, List[]]",
        ),
        (
            "Normal[LazyTake[LazyFoldList[Plus,7,LazyRange[]],1]]",
            "List[7]",
        ),
        ("Normal[LazyTable[i,{i,3/2,1/2,-1/2}]]", "List[3/2, 1, 1/2]"),
        (
            "Take[LazySubsets[{a,b}],3]",
            "List[List[], List[a], List[b]]",
        ),
        (
            "Take[LazyTuples[{{1,2},{a,b}}],2]",
            "List[List[1, a], List[1, b]]",
        ),
        (
            "Normal[LazyPermutations[{2,1}]]",
            "List[List[1, 2], List[2, 1]]",
        ),
    ] {
        let mut outcomes = Vec::new();
        for breakpoint in [false, true] {
            let mut s = delivery(breakpoint);
            s.enable_tracing(false);
            let done = s
                .eval_request(source)
                .unwrap_or_else(|e| panic!("{source} breakpoint={breakpoint}: {e:?}"));
            assert_eq!(
                done.value.to_string(),
                wanted,
                "{source} breakpoint={breakpoint}"
            );
            outcomes.push(done);
        }
        assert_eq!(outcomes[0], outcomes[1], "{source}");
    }
}

#[test]
fn iterator_products_and_lazy_pulls_charge_the_same_resource_limits() {
    for (source, expected, hits) in [
        // The entire static product exceeds the generated-element limit,
        // while the first bound alone would hit iteration work first.
        (
            "Table[hits++,{5},{2}]",
            EvalTerminationReason::GeneratedElementLimit,
            0,
        ),
        (
            "Table[hits++,{2},{3}]",
            EvalTerminationReason::GeneratedElementLimit,
            0,
        ),
        (
            "Do[hits++,{i,3},{j,i}]",
            EvalTerminationReason::IterationWorkLimit,
            1,
        ),
        (
            "Sum[hits++,{5}]",
            EvalTerminationReason::IterationWorkLimit,
            0,
        ),
        (
            "Product[hits++,{5}]",
            EvalTerminationReason::IterationWorkLimit,
            0,
        ),
        (
            "Normal[LazySelect[Function[x,(hits++;False)],LazyRange[]]]",
            EvalTerminationReason::IterationWorkLimit,
            4,
        ),
    ] {
        let mut outcomes = Vec::new();
        for breakpoint in [false, true] {
            let mut s = delivery(breakpoint);
            s.enable_tracing(false);
            s.set_iteration_work_limit(4);
            s.set_generated_element_limit(5);
            s.eval_request("hits=0").unwrap();
            let done = s.eval_request(source).unwrap();
            assert_eq!(
                done.termination,
                Some(expected),
                "{source} breakpoint={breakpoint}"
            );
            assert!(
                done.messages
                    .iter()
                    .any(|m| m.symbol == "General" && m.tag == "reslim")
            );
            assert_eq!(s.eval_request("hits").unwrap().value, int(hits));
            assert_eq!(s.eval_request("Sum[i,{i,4}]").unwrap().value, int(10));
            outcomes.push(done);
        }
        assert_eq!(outcomes[0], outcomes[1], "{source}");
    }
}

#[test]
fn pull_budget_survives_input_and_iterator_budget_unwinds_on_cancel() {
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.enable_tracing(false);
        s.set_iteration_work_limit(4);
        s.eval_request("i=99;n=0").unwrap();
        let wait = s
            .eval_request(r#"Do[If[i==2,InputString["bound"]],{i,4}]"#)
            .unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("bound")
            }
        );
        s.request_cancel_handle().cancel();
        s.finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(
            s.eval_request("{i,Sum[i,{i,4}]}")
                .unwrap()
                .value
                .to_string(),
            "List[99, 10]"
        );
        let wait = s
            .eval_request(
                r#"Take[LazyMap[Function[x,(n++;If[x==3,InputString["pull"]];x)],LazyRange[]],5]"#,
            )
            .unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("pull")
            }
        );
        let done = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(
            done.termination,
            Some(EvalTerminationReason::IterationWorkLimit)
        );
        assert_eq!(s.eval_request("n").unwrap().value, int(4));
    }
}

#[test]
fn held_overrides_and_named_producers_resume_in_argument_order() {
    compare(
        r#"Table[Evaluate[(InputString["body"];7)],{i,(InputString["bound"];2)}]"#,
        &[("body", ""), ("bound", "")],
        list(vec![int(7), int(7)]),
    );
    compare(
        r#"First[LazyTake[LazyRange[],0],InputString["fallback"]]"#,
        &[("fallback", "empty")],
        text("empty"),
    );
    compare(
        r#"Table[f=Function[x,x+1]; f[(InputString["arg"];f=Function[x,x+10];i)],{i,2}]"#,
        &[("arg", ""), ("arg", "")],
        list(vec![int(2), int(3)]),
    );
    compare(
        r#"f:=(InputString["head"];Function[x,x+1]);Table[f[2],{1}]"#,
        &[("head", "")],
        list(vec![int(3)]),
    );
}

#[test]
fn capability_denial_preserves_held_work_and_the_input_queue() {
    for source in [r#"Table[InputString["body"],{2}]"#, "Normal[t]"] {
        let mut outcomes = Vec::new();
        for breakpoint in [false, true] {
            let mut s = delivery(breakpoint);
            s.enable_tracing(false);
            s.eval_request(
                r#"t=LazyTake[LazyNestList[Function[x,(InputString["producer"];x+1)],1],2]"#,
            )
            .unwrap();
            s.queue_input_response("saved");
            s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
            let denied = s.eval_request(source).unwrap();
            assert_eq!(denied.value, Expr::system_symbol("$Failed"));
            assert!(!denied.messages.is_empty());
            s.set_capability_policy(CapabilityPolicy::unrestricted());
            assert_eq!(
                s.eval_request("InputString[]").unwrap().value,
                text("saved")
            );
            outcomes.push(denied);
        }
        assert_eq!(outcomes[0], outcomes[1]);
    }
}

#[test]
fn projected_table_and_growing_lazy_output_hit_memory_limits() {
    for source in [
        "Table[i,{i,10000}]",
        "Normal[LazyTake[LazyRange[],10000]]",
        "Take[LazyMap[Function[x,Table[i,{i,10000}]],LazyRange[]],1]",
    ] {
        for breakpoint in [false, true] {
            let mut s = delivery(breakpoint);
            s.enable_tracing(false);
            let mut limits = s.resource_limits();
            limits.eval_memory_limit = Some(100_000);
            s.set_resource_limits(limits);
            assert_eq!(s.eval_request("Sum[i,{i,2}]").unwrap().value, int(3));
            let done = s.eval_request(source).unwrap();
            assert_eq!(
                done.termination,
                Some(EvalTerminationReason::MemoryLimit),
                "{source} breakpoint={breakpoint}"
            );
            assert!(
                done.messages
                    .iter()
                    .any(|m| m.symbol == "General" && m.tag == "memlim")
            );
            assert!(s.pending_input_request().is_none());
        }
    }
}
