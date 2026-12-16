//! Run the admitted VM programs through direct requests and debugger suspension.
use rum_core::{Atom, BigInt, Expr, Symbol};
use rum_runtime::{
    Capability, CapabilityPolicy, RuleApplicationSource, RuntimeInputRequest, Session,
    SessionEvalResponse, SessionRequestError, SessionRequestFailure, TraceEvent,
};
use std::collections::HashMap;

fn session() -> Session {
    let mut session = Session::new();
    rum_stdlib::install_core(&mut session);
    session.enable_tracing(true);
    session
}

// Exercise both delivery paths even when the program has no guest reads.
// A second request during a wait must still go through the normal busy check.
struct Delivery {
    inner: Session,
    breakpoint: bool,
}

fn delivery(breakpoint: bool) -> Delivery {
    Delivery {
        inner: session(),
        breakpoint,
    }
}

impl std::ops::Deref for Delivery {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.inner
    }
}

impl std::ops::DerefMut for Delivery {
    fn deref_mut(&mut self) -> &mut Session {
        &mut self.inner
    }
}

impl Delivery {
    fn eval_request(&mut self, source: &str) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if !self.breakpoint || self.vm_paused() || self.pending_input_request().is_some() {
            return self.inner.eval_request(source);
        }
        self.vm_pause_handle().unwrap().request_pause();
        let wait = self.inner.eval_request(source).unwrap_err();
        assert_eq!(wait.error, SessionRequestError::Paused, "{source}");
        assert!(self.vm_paused() && self.pending_input_request().is_none());
        let result = self.inner.resume_paused_vm_request(false);
        let (messages, prints, trace) = match &result {
            Ok(done) => (&done.messages, &done.prints, &done.trace),
            Err(failed) => (&failed.messages, &failed.prints, &failed.trace),
        };
        assert!(messages.starts_with(&wait.messages) && prints.starts_with(&wait.prints));
        assert!(trace.starts_with(&wait.trace));
        result
    }
}

fn run(
    source: &str,
    plan: &[(&str, &str)],
    breakpoint: bool,
    queued: bool,
) -> (SessionEvalResponse, Vec<SessionRequestFailure>) {
    let mut s = delivery(breakpoint);
    if queued {
        for &(_, answer) in plan {
            s.queue_input_response(answer);
        }
    }
    let mut result = s.eval_request(source);
    let mut pauses = Vec::new();
    if !queued {
        for &(prompt, answer) in plan {
            let mut pause = result.expect_err("missing input wait");
            let request = RuntimeInputRequest::new(prompt);
            assert_eq!(s.pending_input_request(), Some(&request));
            assert_eq!(pause.error, SessionRequestError::InputRequired { request });
            align_trace(&mut pause.trace);
            pauses.push(pause);
            result = s.resume_eval_request_with_input(answer);
        }
    }
    let mut done = result.unwrap();
    assert_eq!(s.pending_input_request(), None);
    align_trace(&mut done.trace);
    for pause in &pauses {
        assert!(done.trace.starts_with(&pause.trace), "{source}");
        assert!(
            done.messages.starts_with(&pause.messages) && done.prints.starts_with(&pause.prints)
        );
    }
    // Detect skipped reads even when a Scan discards all answers.
    let sentinel = s
        .eval_request(r#"InputString["queue sentinel"]"#)
        .unwrap_err();
    assert_eq!(
        sentinel.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("queue sentinel")
        }
    );
    s.request_cancel_handle().cancel();
    assert!(
        s.finish_cancelled_pending_evaluation_request()
            .unwrap()
            .is_some()
    );
    assert!(s.pending_input_request().is_none());
    // Export the debugger handle only after the direct arm has finished,
    // so that it exercises the unobserved VM path as well.
    assert!(s.vm_pause_handle().is_some());
    (done, pauses)
}

fn compare(source: &str, plan: &[(&str, &str)], expected: Expr) -> SessionEvalResponse {
    let (direct, _) = run(source, plan, false, true);
    assert_eq!(direct.value, expected, "{source}");
    assert!(
        direct.termination.is_none() && direct.messages.is_empty() && direct.prints.is_empty(),
        "{source}"
    );
    let (reference, pauses) = run(source, plan, false, false);
    assert_eq!(direct, reference, "{source}");
    assert_eq!(run(source, plan, true, true).0, direct, "{source}");
    let (vm, vm_pauses) = run(source, plan, true, false);
    assert_eq!(vm, direct, "{source}");
    assert_eq!(vm_pauses, pauses, "{source}");
    vm
}

// Independent requests mint hygienic binders from a process-wide counter.
// Canonicalize only fresh identities in first-seen order, preserving aliasing.
fn align_trace(trace: &mut [TraceEvent]) {
    let mut binders = HashMap::new();
    for event in trace {
        match event {
            TraceEvent::DefinitionStored { value, .. } => *value = align(value, &mut binders),
            TraceEvent::RuleApplied {
                input,
                rule,
                result,
                ..
            } => {
                *input = align(input, &mut binders);
                *rule = align(rule, &mut binders);
                *result = align(result, &mut binders);
            }
            TraceEvent::EvaluationPass { before, after } => {
                *before = align(before, &mut binders);
                *after = align(after, &mut binders);
            }
        }
    }
}

const FRESH: u64 = 1 << 63;

fn align(expr: &Expr, binders: &mut HashMap<Symbol, Symbol>) -> Expr {
    match expr {
        Expr::Atom(Atom::Symbol(s)) if s.identity().is_some_and(|id| id & FRESH != 0) => {
            let next = FRESH | (binders.len() as u64 + 1);
            let name = binders
                .entry(*s)
                .or_insert_with(|| Symbol::with_identity(s.context(), s.name(), next));
            Expr::Atom(Atom::Symbol(*name))
        }
        Expr::Call { head, args } => Expr::call(
            align(head, binders),
            args.iter().map(|arg| align(arg, binders)).collect(),
        ),
        _ => expr.clone(),
    }
}

#[test]
fn fresh_binder_alignment_preserves_aliasing_and_ordinary_identities() {
    let name = |id| Expr::Atom(Atom::Symbol(Symbol::with_identity("Global`", "x", id)));
    let trace = |first, second, ordinary| {
        let mut events = [
            TraceEvent::EvaluationPass {
                before: name(FRESH | first),
                after: name(ordinary),
            },
            TraceEvent::EvaluationPass {
                before: Expr::call(name(FRESH | second), vec![name(FRESH | second)]),
                after: name(FRESH | second),
            },
        ];
        align_trace(&mut events);
        events
    };
    assert_eq!(trace(5, 7, 5), trace(7, 5, 5));
    assert_ne!(trace(5, 7, 5), trace(7, 7, 5));
    assert_ne!(trace(5, 7, 5), trace(5, 7, 7));
}

fn int(n: i64) -> Expr {
    Expr::small_integer(n)
}
fn text(s: &str) -> Expr {
    Expr::string(s)
}
fn list(args: Vec<Expr>) -> Expr {
    Expr::call(Expr::system_symbol("List"), args)
}
fn null() -> Expr {
    Expr::system_symbol("Null")
}

#[test]
fn blank_definition_adds_one() {
    compare("f[x_] := x + 1; f[2]", &[], int(3));
}

#[test]
fn delayed_definition_pauses_once_and_resumes_to_the_reply() {
    compare(
        r#"f[x_] := InputString["p"]; f[2]"#,
        &[("p", "  2+3  ")],
        text("  2+3  "),
    );
    compare(
        "f[x_] := (InputString[x]; x); 40 + f[2]",
        &[("2", "")],
        int(42),
    );
}

#[test]
fn map_named_function_adds_one() {
    compare(
        "Map[Function[x, x + 1], {1, 2, 3}]",
        &[],
        list(vec![int(2), int(3), int(4)]),
    );
}

#[test]
fn map_and_scan_pause_inside_callback_in_element_order() {
    let plan = [("3", "third"), ("1", ""), ("2", "second")];
    for name in ["Map", "Scan"] {
        let source = format!("{name}[Function[x, {{x, InputString[x], x + 1}}], {{3,1,2}}]");
        let rows = [3, 1, 2]
            .into_iter()
            .zip(plan)
            .map(|(n, (_, line))| list(vec![int(n), text(line), int(n + 1)]))
            .collect();
        let done = compare(
            &source,
            &plan,
            if name == "Map" { list(rows) } else { null() },
        );
        let callbacks: Vec<_> = done.trace.iter().filter_map(|event| match event {
            TraceEvent::EvaluationPass { before: Expr::Call { head, args }, .. } if matches!(head.as_ref(), Expr::Call {head,..} if head.as_ref()==&Expr::system_symbol("Function")) => Some(args[0].clone()), _=>None
        }).collect();
        assert_eq!(callbacks, [int(3), int(1), int(2)]);
    }
}

#[test]
fn direct_and_paused_nested_calls_agree_on_value_and_call_trace() {
    let source = r#"readItem[z_] := {z, InputString[z], InputString["again"], z+1};
        visit[x_] := Map[Function[y, readItem[y]], x]; {99, visit[{2,1}]}"#;
    let row = |n, line, again| list(vec![int(n), text(line), text(again), int(n + 1)]);
    let done = compare(
        source,
        &[
            ("2", "first"),
            ("again", "A"),
            ("1", "last"),
            ("again", "B"),
        ],
        list(vec![
            int(99),
            list(vec![row(2, "first", "A"), row(1, "last", "B")]),
        ]),
    );
    let calls: Vec<_> = done
        .trace
        .iter()
        .filter_map(|event| match event {
            TraceEvent::RuleApplied {
                source: RuleApplicationSource::DownValue,
                input,
                ..
            } => Some(input.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, ["visit[List[2, 1]]", "readItem[2]", "readItem[1]"]);
}

#[test]
fn exact_symbol_is_literal_and_blank_binds_only_its_own_call() {
    let source = "f[x] := 7; f[y_] := y; f[x] := 9; g[x_] := {x, f[x], free[x]}; {g[z], f[x]}";
    let z = Expr::symbol("z");
    compare(
        source,
        &[],
        list(vec![
            list(vec![
                z.clone(),
                z.clone(),
                Expr::call(Expr::symbol("free"), vec![z]),
            ]),
            int(9),
        ]),
    );
    compare(
        "same[2] := x; outer[x_] := same[x]; outer[2]",
        &[],
        Expr::symbol("x"),
    );
}

#[test]
fn nested_iterators_capture_and_shadow_lexical_parameters_across_reads() {
    let source = "Map[Function[x, {Map[Function[y, {x + y, InputString[x]}], {1}], Map[Function[x, x + 1], {10}]}], {2,3}]";
    let row = |sum, line| {
        list(vec![
            list(vec![list(vec![int(sum), text(line)])]),
            list(vec![int(11)]),
        ])
    };
    compare(
        source,
        &[("2", "a"), ("3", "b")],
        list(vec![row(3, "a"), row(4, "b")]),
    );
}

#[test]
fn slot_callback_suspends_inside_scan_nested_in_map() {
    compare(
        "Map[Function[x, Scan[Function[InputString[x + #]], {1,2}]], {3,5}]",
        &[("4", "a"), ("5", "b"), ("6", "c"), ("7", "d")],
        list(vec![null(), null()]),
    );
}

#[test]
fn empty_traversals_skip_callback_and_integer_plus_is_exact() {
    compare(
        "Plus[1,x]",
        &[],
        Expr::call(Expr::system_symbol("Plus"), vec![int(1), Expr::symbol("x")]),
    );
    compare("Map[Function[x, InputString[]], {}]", &[], list(vec![]));
    compare("Scan[Function[x, InputString[]], {}]", &[], null());
    compare(
        "9223372036854775807 + 1",
        &[],
        Expr::integer(BigInt::from(i64::MAX) + 1),
    );
    compare("InputString[]", &[("", "")], text(""));
}

#[test]
fn stable_inert_own_value_observes_later_symbol_bindings() {
    compare("Clear[a, x]; x = {a}; a = 1; x", &[], list(vec![int(1)]));
    compare("Clear[a, x]; x = {a}; x; a = 1; x", &[], list(vec![int(1)]));
    compare(
        "Clear[a, x]; x = {a}; Block[{a = 1}, x]",
        &[],
        list(vec![int(1)]),
    );
    compare(
        "Clear[a, x]; x = {a}; Block[{a = 1}, x]; x",
        &[],
        list(vec![Expr::symbol("a")]),
    );
    compare(
        "Clear[a, x]; x = List[List[a]]; a = 2; x",
        &[],
        list(vec![list(vec![int(2)])]),
    );
}

#[test]
fn definitions_and_engine_survive_request_boundaries_and_abandonment() {
    let mut vm = delivery(false);
    let mut reference = delivery(true);
    for s in [&mut vm, &mut reference] {
        s.eval_request("f[x_] := InputString[x]; f[2] := 9")
            .unwrap();
        s.eval_request("f[1]").unwrap_err();
        assert!(s.eval_request("1").is_err());
        s.request_cancel_handle().cancel();
        let done = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(
            done.termination,
            Some(rum_runtime::EvalTerminationReason::Cancelled)
        );
        assert_eq!(s.eval_request("f[2]").unwrap().value, int(9));
        let pending = s.eval_request("f[7]").unwrap_err();
        assert_eq!(
            pending.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("7")
            }
        );
        assert_eq!(
            s.resume_eval_request_with_input("ok").unwrap().value,
            text("ok")
        );
    }
    assert_eq!(
        vm.inspect_definition_catalog("f"),
        reference.inspect_definition_catalog("f")
    );
    assert_eq!(vm.eval_request("Times[2,3]").unwrap().value, int(6));
    assert_eq!(
        reference.eval_request("Factorial[3]").unwrap().value,
        int(6)
    );
    assert_eq!(vm.eval_request("Factorial[3]").unwrap().value, int(6));
    // After a resume, request a breakpoint and advance one instruction
    // to prove that the stepping handle still controls this machine.
    vm.vm_pause_handle().unwrap().request_pause();
    let stop = vm.eval_request("f[2]").unwrap_err();
    assert_eq!(stop.error, SessionRequestError::Paused);
    let step = vm.resume_paused_vm_request(true).unwrap_err();
    assert_eq!(step.error, SessionRequestError::Paused);
    assert_eq!(vm.resume_paused_vm_request(false).unwrap().value, int(9));
    assert!(vm.pending_input_request().is_none());
    compare(
        r#"f[0] := InputString["bottom"]; f[n_] := (f[Plus[n,-1]]; n); f[3]"#,
        &[("bottom", "ok")],
        int(3),
    );
}

#[test]
fn input_uses_the_installed_capability_policy_before_consuming_a_reply() {
    let mut results = Vec::new();
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
        s.queue_input_response("saved");
        let denied = s.eval_request("InputString[]").unwrap();
        assert_eq!(denied.value, Expr::system_symbol("$Failed"));
        assert!(
            denied
                .messages
                .iter()
                .any(|m| m.symbol == "General" && m.tag == "sandbox")
        );
        assert!(s.pending_input_request().is_none());
        s.set_capability_policy(CapabilityPolicy::unrestricted());
        assert_eq!(
            s.eval_request("InputString[]").unwrap().value,
            text("saved")
        );
        // CompoundExpression holds its arguments. Its own denial must precede
        // the otherwise permitted interactive effect in the first operand.
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
        let held = s.eval_request(r#"InputString["must not run"]; 1"#).unwrap();
        assert_eq!(held.value, Expr::system_symbol("$Failed"));
        assert!(s.pending_input_request().is_none());
        results.push((denied, held));
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn unsupported_work_after_a_read_fails_on_the_pinned_engine() {
    let mut s = session();
    let wait = s.eval_request("1 + InputString[]").unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("")
        }
    );
    let done = s.resume_eval_request_with_input("x").unwrap();
    assert_eq!(done.value, s.lower_text(r#"Plus[1,"x"]"#).unwrap());
    assert!(done.messages.is_empty() && s.pending_input_request().is_none());
    // A residual alone would not distinguish the installed canonicalizer
    // from blindly rebuilding the call around the reply.
    compare(
        "Plus[1,InputString[],2]",
        &[("", "x")],
        s.lower_text(r#"Plus[3,"x"]"#).unwrap(),
    );

    // The parked addition, unlike a fresh call, cannot use a new handler.
    let wait = s.eval_request("out = 1 + InputString[]").unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("")
        }
    );
    s.register_builtin(rum_runtime::BuiltinSpec::ordinary(
        "Plus",
        "host addition",
        |_, _, _| Ok(int(41)),
        rum_runtime::kernel_api::MemoryGrowthContract::NonAmplifying,
    ));
    let error = s.resume_eval_request_with_input("x").unwrap_err();
    assert!(matches!(error.error, SessionRequestError::Other {message}
        if message.contains("stale VM binding for Plus")));
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.eval_request("out").unwrap().value, Expr::symbol("out"));
    assert_eq!(s.eval_request("1 + 2").unwrap().value, int(41));
    assert_eq!(session().eval_request("1 + 2").unwrap().value, int(3));
}

#[test]
fn replacement_handlers_cannot_run_with_standard_vm_semantics() {
    use rum_runtime::{BuiltinSpec, kernel_api::MemoryGrowthContract};
    // A fresh Scan override runs by its own contract: 41, not the canonical
    // callback, and the InputString in the abandoned body never runs.
    let replacement = BuiltinSpec::ordinary(
        "Scan",
        "Host override",
        |_, _, _| Ok(int(41)),
        MemoryGrowthContract::NonAmplifying,
    );
    let mut s = session();
    s.register_builtin(replacement);
    let done = s
        .eval_request("Scan[Function[x, InputString[]], {1}]")
        .unwrap();
    assert_eq!(done.value, int(41));
    assert!(s.pending_input_request().is_none());

    // Compiled work made stale by a later replacement is refused at issue:
    // neither handler runs, no input is consumed and nothing is stored.
    let mut s = session();
    s.vm_pause_handle().unwrap().request_pause();
    let paused = s
        .eval_request("Scan[Function[x, InputString[]], {1}]")
        .unwrap_err();
    assert_eq!(paused.error, SessionRequestError::Paused);
    s.register_builtin(replacement);
    let mut stale = s.resume_paused_vm_request(true);
    let mut steps = 0;
    while matches!(&stale, Err(wait) if wait.error == SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 50, "paused Scan did not advance");
        stale = s.resume_paused_vm_request(true);
    }
    let stale = stale.unwrap_err();
    assert!(
        matches!(stale.error, SessionRequestError::Other { ref message }
            if message.contains("stale VM binding for Scan")),
        "{:?}",
        stale.error
    );
    assert!(s.pending_input_request().is_none());

    // An implicit instruction site stays closed: a replaced Plus must not
    // run inside the canonical Increment, and x keeps its value.
    let mut s = session();
    s.enable_tracing(false);
    s.eval_request("x=7").unwrap();
    s.register_builtin(BuiltinSpec::ordinary(
        "Plus",
        "Host override",
        |_, _, _| Ok(int(41)),
        MemoryGrowthContract::NonAmplifying,
    ));
    let err = s.eval_request("Increment[x]").unwrap_err();
    assert!(matches!(err.error, SessionRequestError::Other { message }
        if message.contains("unsupported handler or attributes for Plus")));
    assert_eq!(s.eval_request("x").unwrap().value, int(7));
}

#[path = "suspension_vm/control.rs"]
mod control;
#[path = "suspension_vm/guest_edges.rs"]
mod guest_edges;
#[path = "suspension_vm/leaves.rs"]
mod leaves;
#[path = "suspension_vm/probes.rs"]
mod probes;
#[path = "suspension_vm/resources.rs"]
mod resources;
#[path = "suspension_vm/stores.rs"]
mod stores;

#[path = "suspension_vm/feedback.rs"]
mod feedback;

#[test]
fn prepared_targets_revisit_the_result_after_commit_and_preserve_rhs_order() {
    compare(
        r#"f[(InputString["lhs"];x=3)] = (InputString["rhs"];x)"#,
        &[("rhs", ""), ("lhs", "")],
        int(3),
    );
    compare(
        r#"Rule[(InputString["lhs"]; x=3), (InputString["rhs"]; x)]"#,
        &[("lhs", ""), ("rhs", "")],
        Expr::call(Expr::system_symbol("Rule"), vec![int(3), int(3)]),
    );
    compare(
        r#"f[{x_, InputString["slot"]}] := x; f[{9, "key"}]"#,
        &[("slot", "key")],
        int(9),
    );
}

#[test]
fn unsupported_upvalue_dispatch_is_rejected_before_the_tag_is_stored() {
    let mut s = session();
    let done = s
        .eval_request("TagSetDelayed[t, Print[t], 7]; Print[t]")
        .unwrap();
    assert_eq!(done.value, int(7));
    assert!(done.prints.is_empty() && done.messages.is_empty());
    assert_eq!(s.eval_request("Print[t]").unwrap().value, int(7));

    // A read is an instruction with a pending reply, not a terminal
    // primitive. Its unsupported tag must be refused *before* commit.
    let mut s = session();
    let error = s
        .eval_request("TagSetDelayed[t, InputString[t], 7]; InputString[t]")
        .unwrap_err();
    assert!(s.pending_input_request().is_none());
    assert!(matches!(error.error, SessionRequestError::Other { message }
        if message.contains("unsupported upvalue target")));
    assert_eq!(
        s.eval_request("UpValues[t]").unwrap().value,
        Expr::call(Expr::system_symbol("List"), vec![])
    );
}

#[path = "suspension_vm/iteration.rs"]
mod iteration;

#[path = "suspension_vm/operand_memory.rs"]
mod operand_memory;

#[path = "suspension_vm/rule_list_memory.rs"]
mod rule_list_memory;

#[path = "suspension_vm/rule_list_stops.rs"]
mod rule_list_stops;

#[path = "suspension_vm/exact_match.rs"]
mod exact_match;

#[path = "suspension_vm/trace_depth.rs"]
mod trace_depth;
