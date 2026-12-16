use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::{
    frames::Frame,
    machine::Machine,
    scope::{Phase, Scope},
};
use std::collections::HashSet;
use std::mem::discriminant;

fn vm_session() -> Session {
    let mut session = Session::new_suspension_vm();
    test_builtins::register_test_vm_template_builtins(&mut session);
    // The runtime crate has no stdlib dependency. Its Map instruction must
    // drive the callback itself. The session/trace tests install the real spec.
    for name in ["Map", "Scan"] {
        session.register_vm_fixture(BuiltinSpec::ordinary(
            name,
            "",
            |s, h, _| s.vm_forbidden_native(h, "VM entered a native callback loop"),
            MemoryGrowthContract::Incremental,
        ));
    }
    session.register_vm_fixture(BuiltinSpec::ordinary_with_hold(
        "Table",
        "",
        HoldAttribute::HoldAll,
        |s, h, _| s.vm_forbidden_native(h, "VM entered native iterator"),
        MemoryGrowthContract::Incremental,
    ));
    session
}

#[test]
fn nested_bytecode_parks_the_callee_and_completed_map_prefix() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let expr = session
        .lower_text(
            r#"readItem[z_] := {z, InputString[z], InputString["again"], z+1};
        visit[x_] := Map[Function[y, readItem[y]], x]; {99, visit[{2,1}]}"#,
        )
        .unwrap();
    let mut machine = Machine::new(&session, expr).unwrap();
    let ops = machine.program.blocks.iter().flatten();
    assert_eq!(machine.program.blocks.len(), 4);
    // The tenth opcode guards the held sequence before any of its effects.
    assert_eq!(
        ops.clone().map(discriminant).collect::<HashSet<_>>().len(),
        10
    );
    assert_eq!(ops.count(), 24);
    session.queue_input_response("first");
    session.queue_input_response("A");
    let result = machine.run_until_input(&mut session);
    assert!(
        matches!(result, Err(EvalError::InputRequired { request }) if request == RuntimeInputRequest::new("1"))
    );
    assert!(matches!(
        &machine.frames[..],
        [
            Frame::Code(_),
            Frame::Code(_),
            Frame::Each(_),
            Frame::Code(_),
            Frame::Code(_)
        ]
    ));
    let row = Expr::call(
        system_expr("List"),
        vec![
            Expr::small_integer(2),
            Expr::string("first"),
            Expr::string("A"),
            Expr::small_integer(3),
        ],
    );
    assert_eq!(
        machine.values,
        [Expr::small_integer(99), row, Expr::small_integer(1)]
    );
}

#[test]
fn deep_guest_calls_park_and_return_using_vm_frames() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    session.set_native_stack_limit(128 << 20);
    session.set_recursion_limit(8192);
    let expr = session
        .lower_text(r#"f[0] := InputString["bottom"]; f[n_] := (f[Plus[n,-1]]; n); f[2048]"#)
        .unwrap();
    let mut machine = Machine::new(&session, expr.clone()).unwrap();
    let result = machine.run_until_input(&mut session);
    assert!(
        matches!(result, Err(EvalError::InputRequired { request }) if request == RuntimeInputRequest::new("bottom"))
    );
    assert_eq!(machine.frames.len(), 2050);
    // Exercise the actual request/resume protocol at the same depth.
    let mut paused = vm_session();
    let mut queued = vm_session();
    for s in [&mut paused, &mut queued] {
        s.set_native_stack_limit(128 << 20);
        s.set_recursion_limit(8192);
        s.enable_tracing(true);
    }
    queued.queue_input_response("ok");
    let direct = queued.eval_expr_request(expr.clone()).unwrap();
    let wait = paused.eval_expr_request(expr).unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("bottom")
        }
    );
    assert!(direct.trace.starts_with(&wait.trace));
    let done = paused.resume_eval_request_with_input("ok").unwrap();
    assert_eq!(
        done.trace
            .iter()
            .filter(|e| matches!(e, TraceEvent::RuleApplied { .. }))
            .count(),
        2049
    );
    assert_eq!(done.value, Expr::small_integer(2048));
    assert_eq!(done, direct);
}

#[test]
fn unsupported_patterns_heads_and_operands_are_rejected() {
    let mut session = vm_session();
    assert!(matches!(
        session.eval_request("f[").unwrap_err().error,
        SessionRequestError::Syntax(_)
    ));
    // Trips 1 and 2 alone would also pass for an identity handler.
    let table = session
        .eval_request("Table[System`Factorial[x],{x,3}]")
        .unwrap();
    assert_eq!(table.value, session.lower_text("{1,2,6}").unwrap());
    assert!(table.messages.is_empty());
    for (source, expected) in [
        (r#"Plus[1,"x"]"#, r#"Plus[1,"x"]"#),
        (r#"Plus[1,"x",2]"#, r#"Plus[3,"x"]"#),
    ] {
        let done = session.eval_request(source).unwrap();
        assert_eq!(done.value, session.lower_text(expected).unwrap());
        assert!(done.messages.is_empty());
    }
    assert!(
        matches!(session.eval_request("Plus[1,Slot[17]]").unwrap_err().error,
        SessionRequestError::Other {message} if message.contains("unbound function slot"))
    );
    let stored = session.eval_request("f[x__, y_] := x").unwrap();
    assert_eq!(stored.value, system_expr("Null"));
    assert!(stored.messages.is_empty());
    let done = session.eval_request("g[f[1,2,3],9]").unwrap();
    assert_eq!(done.value, session.lower_text("g[1,2,9]").unwrap());
    assert!(done.messages.is_empty());

    // An already-issued definition cannot use a replacement that arrived
    // while its last active lhs child was parked. No partial pattern store.
    let mut stale = vm_session();
    let wait = stale
        .eval_request(r#"h[x__, (InputString["lhs"]; 0)] := x"#)
        .unwrap_err();
    assert!(
        matches!(wait.error, SessionRequestError::InputRequired { request } if request.prompt == "lhs")
    );
    stale.register_builtin(BuiltinSpec::ordinary(
        "SetDelayed",
        "fresh override",
        |_, _, _| Ok(Expr::small_integer(41)),
        MemoryGrowthContract::NonAmplifying,
    ));
    let rejected = stale.resume_eval_request_with_input("ok").unwrap_err();
    assert!(
        matches!(rejected.error, SessionRequestError::Other { message }
        if message.contains("stale VM binding for SetDelayed"))
    );
    assert!(stale.pending_input_request().is_none());
    assert_eq!(
        stale.eval_request("h[1,2,0]").unwrap().value,
        stale.lower_text("h[1,2,0]").unwrap()
    );
    assert_eq!(
        stale.eval_request("u := 0").unwrap().value,
        Expr::small_integer(41)
    );

    // A default Scan of an atom has no level-one parts. A nonempty
    // collection visits the actual operands in order and discards results.
    let done = session.eval_request("Scan[Function[x,x], 1]").unwrap();
    assert_eq!(done.value, system_expr("Null"));
    assert!(done.messages.is_empty());
    let scan = session
        .eval_request("Scan[Function[x,Print[x]], {3,1,2}]")
        .unwrap();
    assert_eq!(scan.value, system_expr("Null"));
    assert_eq!(scan.prints, ["3", "1", "2"]);
    assert!(scan.messages.is_empty());
    for (source, reason) in [
        ("Map[g,{1}]", "expected a Function callback"),
        ("Scan[Function[x,x],Slot[17]]", "unbound function slot"),
        (
            "Scan[Function[x,If[True,Slot[17]]],{3}]",
            "unbound function slot",
        ),
    ] {
        let failure = session.eval_request(source).unwrap_err();
        assert!(
            matches!(&failure.error, SessionRequestError::Other {message} if message.contains(reason)),
            "{source}: {:?}",
            failure.error
        );
        assert!(session.pending_input_request().is_none());
    }
    // An embedding can supply the same interned text with a distinct identity.
    let named = Symbol::with_identity("System`", "Plus", 17);
    let call = Expr::call(
        Expr::Atom(Atom::Symbol(named)),
        vec![Expr::small_integer(2), Expr::small_integer(3)],
    );
    assert!(matches!(session.evaluate(call), Err(EvalError::VmError(_))));
}

#[test]
fn active_vm_bytes_transfer_to_pending_and_release_on_completion_and_cancel() {
    use crate::runtime::debug_tools::resources::{MemoryOwner, occurrence::session_breakdown};
    let make = || {
        let mut s = Session::new();
        test_builtins::register_test_vm_template_builtins(&mut s);
        s.resource_limits.eval_memory_limit = Some(usize::MAX);
        s
    };
    let program =
        |n| format!(r#"f[0] := InputString["bottom"]; f[n_] := (f[Plus[n,-1]]; n); f[{n}]"#);
    let mut shallow_vm_peak = 0;
    for depth in [3, 5] {
        for cancel in [false, true] {
            let mut s = make();
            let wait = s.eval_request(&program(depth)).unwrap_err();
            assert!(matches!(
                wait.error,
                SessionRequestError::InputRequired { .. }
            ));
            s.assert_maintained_memory_accounting();
            let snapshot = session_breakdown(&s);
            let pending = snapshot.field("pending_suspension").ceiling_bytes();
            assert!(pending > 0);
            assert_eq!(s.engine.active_bytes(), 0);
            let total = s.accounting_route.as_ref().unwrap().total_bytes.unwrap();
            assert_eq!(snapshot.total().ceiling_bytes(), total);
            let peak = s.peak_memory_proxy_bytes.get();
            if depth == 5 {
                shallow_vm_peak = shallow_vm_peak.max(peak);
            }
            if cancel {
                s.request_cancel_handle().cancel();
                s.finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
            } else {
                assert_eq!(
                    s.resume_eval_request_with_input("done").unwrap().value,
                    Expr::small_integer(depth)
                );
            }
            s.assert_maintained_memory_accounting();
            assert_eq!(
                s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
                0
            );
            assert_eq!(s.engine.active_bytes(), 0);
            println!(
                "depth={depth} cancel={cancel} waiting_total={total} pending={pending} peak={peak} released_total={}",
                s.current_memory_proxy_bytes_for_test()
            );
        }
    }
    // The same source fits through depth five. More live calls must exhaust a
    // ceiling above that measured peak before reaching the new bottom prompt.
    let mut s = make();
    s.resource_limits.eval_memory_limit = Some(shallow_vm_peak + 4096);
    let done = s.eval_request(&program(24)).unwrap();
    assert_eq!(done.termination, Some(EvalTerminationReason::MemoryLimit));
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.engine.active_bytes(), 0);
    s.assert_maintained_memory_accounting();
    println!(
        "live-frame MemoryLimit={} measured_peak={}",
        shallow_vm_peak + 4096,
        s.peak_memory_proxy_bytes.get()
    );
}

#[test]
fn feedback_driver_parks_a_typed_cursor_and_one_child_return_slot() {
    use crate::runtime::vm::feedback::{Cursor, Driver, Predicate, Step};
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "Select",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native predicate loop"),
        MemoryGrowthContract::Incremental,
    ));
    let driver: Driver = |session, _, args, cursor, answer| match (cursor, answer) {
        (start @ Cursor::Start, None) => {
            let Expr::Call { args: items, .. } = &args[0] else {
                panic!("expected test list")
            };
            *start = Cursor::Predicate(Predicate {
                items: items.clone(),
                index: 1,
                limit: 2,
                selected: vec![items[0].clone()],
                unknown: false,
            });
            session.vm_pause_handle().unwrap().request_pause();
            Ok(Step::Continue)
        }
        (Cursor::Predicate(p), None) => Ok(Step::Evaluate(Expr::call(
            system_expr("InputString"),
            vec![p.items[p.index].clone()],
        ))),
        (Cursor::Predicate(p), Some(value)) => {
            p.selected.push(value);
            Ok(Step::Return(Expr::call(
                system_expr("List"),
                std::mem::take(&mut p.selected),
            )))
        }
        _ => panic!("missing feedback cursor or input result"),
    };
    s.install_vm_feedback_driver(driver);
    let source = s.lower_text("Select[{11,22},True]").unwrap();
    let mut m = Machine::new(&s, source).unwrap();
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::VmPaused)
    ));
    assert!(
        matches!(m.frames.last(), Some(Frame::Feedback(f)) if !f.awaiting_answer
        && matches!(&f.cursor, Cursor::Predicate(p) if p.index == 1))
    );

    assert!(
        matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired{request}) if request.prompt=="22")
    );
    assert!(
        matches!(&m.frames[..],[Frame::Code(_),Frame::Feedback(f),Frame::Code(_)]
        if f.awaiting_answer && matches!(&f.cursor,Cursor::Predicate(p) if p.index==1 && p.selected==[Expr::small_integer(11)]))
    );
    m.values.push(Expr::string("reply"));
    assert_eq!(
        m.run_until_input(&mut s).unwrap(),
        Expr::call(
            system_expr("List"),
            vec![Expr::small_integer(11), Expr::string("reply")]
        )
    );
}

#[test]
fn prepared_target_retains_its_prefix_and_commits_once_after_the_last_child() {
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    s.enable_tracing(true);
    let source = s
        .lower_text(r#"f[InputString["first"],InputString["second"]]:=7"#)
        .unwrap();
    let mut machine = Machine::new(&s, source).unwrap();
    for (prompt, prefix) in [("first", None), ("second", Some("one"))] {
        assert!(
            matches!(machine.run_until_input(&mut s),Err(EvalError::InputRequired { request }) if request.prompt == prompt)
        );
        assert!(matches!(
            &machine.frames[..],
            [Frame::Code(_), Frame::Prepared(_), Frame::Code(_)]
        ));
        if let Some(prefix) = prefix {
            assert_eq!(machine.values.last(), Some(&Expr::string(prefix)));
        }
        assert!(
            s.inspect_definition_catalog("f")
                .unwrap_or_default()
                .is_empty()
        );
        let reply = if prompt == "first" { "one" } else { "two" };
        machine
            .values
            .push(s.resume_suspended_evaluation(reply).unwrap());
    }
    s.vm_pause_handle().unwrap().request_pause();
    assert!(matches!(
        machine.run_until_input(&mut s),
        Err(EvalError::VmPaused)
    ));
    assert!(
        s.inspect_definition_catalog("f")
            .unwrap_or_default()
            .is_empty()
    );
    assert_eq!(
        machine.run_until_input(&mut s).unwrap(),
        system_expr("Null")
    );
    assert_eq!(
        s.eval_request(r#"f["one","two"]"#).unwrap().value,
        Expr::small_integer(7)
    );
}

#[test]
fn nested_scopes_park_on_the_vm_and_disarm_in_return_order() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    test_builtins::register_test_control_builtins(&mut session);
    let expr=session.lower_text(r#"WithCleanup[WithCleanup[InputString["body"], InputString["inner"]], InputString["outer"]]"#).unwrap();
    let mut machine = Machine::new(&session, expr).unwrap();
    for (prompt, arms) in [("body", 2), ("inner", 1), ("outer", 0)] {
        assert!(
            matches!(machine.run_until_input(&mut session), Err(EvalError::InputRequired{request}) if request.prompt==prompt)
        );
        assert_eq!(
            machine
                .frames
                .iter()
                .filter(|f| matches!(f,Frame::Scope(scope) if scope.armed_cleanup()))
                .count(),
            arms
        );
        machine
            .values
            .push(session.resume_suspended_evaluation("answer").unwrap());
    }
    assert_eq!(
        machine.run_until_input(&mut session).unwrap(),
        Expr::string("answer")
    );
}

#[test]
fn reconstruction_and_comparison_charge_the_parked_cursor_and_release_it() {
    use crate::runtime::debug_tools::resources::MemoryOwner;
    use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
    use crate::runtime::vm::reconstruct::library::{self, Cursor, Next};

    #[derive(FrameRootTrace)]
    struct PendingPrefix(Vec<Expr>);

    impl Cursor for PendingPrefix {
        fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
            self.0.push(answer.unwrap());
            Ok(Next::Done(Expr::call(system_expr("List"), self.0)))
        }
        fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
            v.visit_vm_capacity(self.0.capacity(), size_of::<Expr>());
        }
    }
    for name in ["MapAt", "Sort"] {
        let mut small = 0;
        for (capacity, cancel) in [(1, false), (256, false), (256, true)] {
            let mut s = vm_session();
            s.register_vm_fixture(BuiltinSpec::ordinary(
                name,
                "",
                |s, h, _| s.vm_forbidden_native(h, "entered native cursor"),
                MemoryGrowthContract::Incremental,
            ));
            s.install_vm_cursor_driver(|_, _, args| {
                let Expr::Atom(Atom::Integer(n)) = &args[0] else {
                    panic!("cursor capacity")
                };
                let mut prefix = Vec::with_capacity(n.as_i64().unwrap() as usize);
                prefix.push(Expr::string("retained child"));
                Ok(Next::Call(
                    Expr::call(system_expr("InputString"), vec![]),
                    Box::new(PendingPrefix(prefix)),
                ))
            });
            s.resource_limits.eval_memory_limit = Some(usize::MAX);
            assert!(matches!(
                s.eval_request(&format!("{name}[{capacity}]"))
                    .unwrap_err()
                    .error,
                SessionRequestError::InputRequired { .. }
            ));
            s.assert_maintained_memory_accounting();
            let pending = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
            if capacity == 1 {
                small = pending;
            } else {
                assert!(
                    pending >= small + (capacity - 1) * size_of::<Expr>(),
                    "{name}: {small} -> {pending}"
                );
            }
            assert_eq!(s.engine.active_bytes(), 0);
            if cancel {
                s.request_cancel_handle().cancel();
                let done = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            } else {
                assert_eq!(
                    s.resume_eval_request_with_input("reply").unwrap().value,
                    Expr::call(
                        system_expr("List"),
                        vec![Expr::string("retained child"), Expr::string("reply")]
                    )
                );
            }
            s.assert_maintained_memory_accounting();
            assert_eq!(
                s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
                0
            );
            println!(
                "{name} slots={capacity} pending_bytes={pending} cancelled={cancel} released=0"
            );
        }
    }
}

#[test]
fn iterator_buffers_and_binding_are_retired_after_a_parked_body() {
    use crate::runtime::debug_tools::resources::MemoryOwner;
    let mut small = 0;
    for (n, cancel) in [(1, false), (64, false), (64, true)] {
        let mut s = vm_session();
        s.eval_request("i=73").unwrap();
        s.resource_limits.eval_memory_limit = Some(usize::MAX);
        s.iteration_product_budget.set((7, 99));
        let failure = s
            .eval_request(&format!(r#"Table[InputString["body"];i,{{i,{n}}}]"#))
            .unwrap_err();
        assert_eq!(
            failure.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("body")
            }
        );
        s.assert_maintained_memory_accounting();
        let pending = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
        if n == 1 {
            small = pending;
        } else {
            assert!(
                pending >= small + (n - 1) * 2 * size_of::<Expr>(),
                "{small} -> {pending}"
            );
        }
        if cancel {
            s.request_cancel_handle().cancel();
            s.finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
        } else {
            for _ in 1..n {
                s.queue_input_response("ok");
            }
            assert_eq!(
                s.resume_eval_request_with_input("ok").unwrap().value,
                Expr::call(
                    system_expr("List"),
                    (1..=n).map(|i| Expr::small_integer(i as i64)).collect()
                )
            );
        }
        assert_eq!(s.iteration_product_budget.get(), (7, 99));
        s.assert_maintained_memory_accounting();
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(73));
        println!("Table count={n} pending_bytes={pending} cancelled={cancel} released=0");
    }
}

#[test]
fn a_parked_literal_symbol_rechecks_its_stability_verdict() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let name = Symbol::system("gMicroParkedSymbol");
    let symbol = Expr::Atom(Atom::Symbol(name));
    assert!(session.symbol_is_atom_evaluation_stable(&name));
    let mut machine = Machine::new(&session, symbol.clone()).unwrap();
    // The fast path pushes a literal frame for a stable atom symbol.
    machine.replace_frames(vec![Frame::Literal(Some(symbol))]);
    // A host installs an own value while the machine is parked. The compiled
    // Push path would resolve it; the literal frame must recheck and re-enter.
    session.install_system_own_value("gMicroParkedSymbol", Expr::small_integer(7));
    assert!(!session.symbol_is_atom_evaluation_stable(&name));
    let result = machine.run_until_input(&mut session).unwrap();
    assert_eq!(result, Expr::small_integer(7));
}

#[test]
fn a_parked_scope_pending_symbol_rechecks_its_stability_verdict() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let name = Symbol::system("gMicroParkedScopeSymbol");
    let symbol = Expr::Atom(Atom::Symbol(name));
    assert!(session.symbol_is_atom_evaluation_stable(&name));
    let mut machine = Machine::new(&session, symbol.clone()).unwrap();
    // The scope hosts a symbol it can deliver without a literal frame.
    machine.replace_frames(vec![Frame::Scope(Box::new(Scope::pending_literal(
        0,
        Phase::Tail,
        symbol,
    )))]);
    // A host installs an own value while the machine is parked. The delivery
    // turn must recheck the verdict and take the compiled Push path.
    session.install_system_own_value("gMicroParkedScopeSymbol", Expr::small_integer(7));
    assert!(!session.symbol_is_atom_evaluation_stable(&name));
    let result = machine.run_until_input(&mut session).unwrap();
    assert_eq!(result, Expr::small_integer(7));
}

#[test]
fn a_paused_scope_pending_literal_survives_the_park() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let mut machine = Machine::new(&session, system_expr("Null")).unwrap();
    machine.replace_frames(vec![Frame::Scope(Box::new(Scope::pending_literal(
        0,
        Phase::Tail,
        system_expr("Null"),
    )))]);
    session.vm_pause_handle().unwrap().request_pause();
    assert!(matches!(
        machine.run_until_input(&mut session),
        Err(EvalError::VmPaused)
    ));
    assert!(matches!(
        machine.frames.last(),
        Some(Frame::Scope(f)) if f.has_pending_literal()
    ));
    assert_eq!(
        machine.run_until_input(&mut session).unwrap(),
        system_expr("Null")
    );
}

#[test]
fn a_parked_literal_inert_data_rechecks_its_stability_verdict() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let name = Symbol::system("gMicroParkedElement");
    let list = Expr::call(system_expr("List"), vec![Expr::Atom(Atom::Symbol(name))]);
    assert!(session.cached_expr_is_evaluation_stable(&list));
    let mut machine = Machine::new(&session, list.clone()).unwrap();
    // The fast path pushes a literal frame for proven inert data.
    machine.replace_frames(vec![Frame::Literal(Some(list.clone()))]);
    session.install_system_own_value("gMicroParkedElement", Expr::small_integer(7));
    assert!(!session.cached_expr_is_evaluation_stable(&list));
    let result = machine.run_until_input(&mut session).unwrap();
    assert_eq!(
        result,
        Expr::call(system_expr("List"), vec![Expr::small_integer(7)])
    );
}

#[test]
fn a_parked_hold_literal_rechecks_its_stability_verdict() {
    let _entry = NativeStackEntry::enter();
    let mut session = vm_session();
    let held = Expr::call(
        system_expr("Hold"),
        vec![Expr::contextual_symbol("Global`", "gMicroParkedHeld")],
    );
    assert!(session.cached_expr_is_evaluation_stable(&held));
    let mut machine = Machine::new(&session, held.clone()).unwrap();
    // Clearing HoldAll makes the held symbol evaluate, so a stale hosted
    // delivery would return Hold[gMicroParkedHeld] instead of Hold[7].
    session.eval_request("gMicroParkedHeld = 7").unwrap();
    assert!(session.cached_expr_is_evaluation_stable(&held));
    machine.replace_frames(vec![Frame::Literal(Some(held))]);
    let hold = Symbol::system("Hold");
    let default_attrs = session.attribute_set_for_symbol(&hold);
    session.set_attribute_set_for_symbol(hold, AttributeSet::empty());
    assert!(!session.cached_expr_is_evaluation_stable(&Expr::call(
        system_expr("Hold"),
        vec![Expr::contextual_symbol("Global`", "gMicroParkedHeld")]
    )));
    let result = machine.run_until_input(&mut session).unwrap();
    assert_eq!(
        result,
        Expr::call(system_expr("Hold"), vec![Expr::small_integer(7)])
    );
    session.set_attribute_set_for_symbol(hold, default_attrs);
}

mod dispatch_loop;
mod iterator_body;
mod reconstruct;
