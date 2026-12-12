use super::{
    events::{Event, Hooks},
    *,
};
use crate::runtime::{
    Capability, CapabilityPolicy, EvalTerminationReason, HoldAttribute, MemoryGrowthContract,
    SessionRequestError, test_builtins,
};
use std::cell::{Cell, RefCell};

mod issue;

fn map_spec() -> BuiltinSpec {
    BuiltinSpec::ordinary(
        "Map",
        "forbidden native loop",
        |s, h, _| s.vm_forbidden_native(h, "entered native Map"),
        MemoryGrowthContract::Incremental,
    )
}
fn session() -> Session {
    let mut s = Session::new_suspension_vm();
    test_builtins::register_test_control_builtins(&mut s);
    s.register_vm_fixture(map_spec());
    s
}
thread_local! {static CALLS: Cell<[usize;3]> = const { Cell::new([0;3]) };}
fn tally(_: &Session, _: Symbol, event: Event<'_>) {
    let mut counts = CALLS.get();
    match event {
        Event::Compiled(body) => {
            assert!(matches!(body, Expr::Call { .. }));
            counts[0] += 1;
        }
        Event::Entered => counts[1] += 1,
        Event::Callback => counts[2] += 1,
        Event::ChildIssue(call) => assert!(matches!(call, Expr::Call { .. })),
        _ => (),
    }
    CALLS.set(counts);
}
fn reenter(s: &mut Session, _: Symbol, event: Event<'_>) {
    if matches!(event, Event::Callback) {
        let side = s.lower_text("hits=hits+1").unwrap();
        s.evaluate(side).unwrap();
    }
}

#[test]
fn callback_issues_and_body_entries_are_not_replayed_by_wake() {
    let mut s = session();
    s.eval_request("hits=0").unwrap();
    let source = "Map[Function[x,InputString[x]],{1,2}]";
    let hooks = Hooks {
        inspect: tally,
        issue: Some(reenter),
    };
    s.with_vm_events(Symbol::system("Map"), hooks, |s| {
        CALLS.set([0;3]);
        let wait = s.eval_request(source).unwrap_err();
        assert!(matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt == "1"));
        assert_eq!(CALLS.get(),[1,1,1]);
        let wait = s.resume_eval_request_with_input("a").unwrap_err();
        assert!(matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt == "2"));
        assert_eq!(s.resume_eval_request_with_input("b").unwrap().value,s.lower_text("{\"a\",\"b\"}").unwrap());
        assert_eq!(CALLS.get(),[1,2,2]);
        assert_eq!(s.eval_request("hits").unwrap().value,Expr::small_integer(2));
        CALLS.set([0;3]);
        s.set_capability_policy(CapabilityPolicy::allow([Capability::Interactive]));
        let denied = s.eval_request(source).unwrap();
        assert_eq!(denied.value,Expr::system_symbol("$Failed"));
        assert_eq!(CALLS.get(),[1,0,0]);
        assert!(s.pending_input_request().is_none());
    });
}

const PREFIX: &str = "reply-not-in-code";
struct Roots {
    prefix: usize,
    capacity: usize,
}
impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, expr: &Expr) {
        self.prefix +=
            usize::from(matches!(expr,Expr::Atom(rum_core::Atom::String(s)) if s==PREFIX));
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
    fn visit_vm_capacity(&mut self, n: usize, size: usize) {
        self.capacity += n * size;
    }
}
fn parked(s: &Session) -> Roots {
    assert_eq!(
        s.pending_vm_return_slots(),
        1,
        "input must own the actual machine return slot"
    );
    let mut roots = Roots {
        prefix: 0,
        capacity: 0,
    };
    s.pending_suspension
        .as_ref()
        .expect("input owner")
        .trace_frame_roots(&mut roots);
    assert!(
        roots.capacity > 0,
        "notification preceded installation of the machine return slot"
    );
    roots
}

#[test]
fn first_input_notice_requires_the_prompt_and_armed_machine() {
    let mut s = session();
    let inspect = |s: &Session, _: Symbol, e: Event<'_>| {
        if let Event::Armed(request) = e {
            assert_eq!(s.pending_input_request(), Some(request));
            assert_eq!(request.prompt, "first");
            parked(s);
            CALLS.set([1, 0, 0]);
        }
    };
    CALLS.set([0; 3]);
    s.with_vm_events(
        Symbol::system("InputString"),
        Hooks {
            inspect,
            issue: None,
        },
        |s| {
            let wait = s.eval_request(r#"InputString["first"]"#).unwrap_err();
            assert!(matches!(
                wait.error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(CALLS.get(), [1, 0, 0]);
            assert_eq!(
                s.resume_eval_request_with_input("one").unwrap().value,
                Expr::string("one")
            );
        },
    );
}

thread_local! {static RETIRED: RefCell<Vec<Symbol>> = const {RefCell::new(Vec::new())};}
fn inspect_park(s: &Session, symbol: Symbol, event: Event<'_>) {
    match event {
        Event::Armed(req) => {
            assert_eq!(s.pending_input_request(), Some(req));
            let roots = parked(s);
            assert_eq!(
                roots.prefix,
                usize::from(req.prompt == "second"),
                "the produced prefix belongs to the parked machine"
            );
        }
        Event::Retired(reason) => {
            assert_eq!(
                reason,
                crate::runtime::suspension::AbandonReason::CancelledRequest
            );
            RETIRED.with_borrow_mut(|v| v.push(symbol));
        }
        _ => (),
    }
}
#[test]
fn reply_prefix_stays_a_live_root_through_step_second_input_and_cancel() {
    use crate::runtime::debug_tools::resources::MemoryOwner;
    let mut s = session();
    for name in ["TestOuter", "TestInner"] {
        s.register_builtin(BuiltinSpec::ordinary_with_hold(
            name,
            "identity tail",
            HoldAttribute::HoldAll,
            |s, _, args| s.evaluate(args[0].clone()),
            MemoryGrowthContract::Delegated,
        ));
        s.test_vm_bind_oracle_witness(
            name,
            Some(|s, req| assert_eq!(s.pending_input_request(), Some(req))),
        );
    }
    s.resource_limits.eval_memory_limit = Some(usize::MAX);
    let hooks = Hooks {
        inspect: inspect_park,
        issue: None,
    };
    let [outer, inner, input] = ["TestOuter", "TestInner", "InputString"].map(Symbol::system);
    let exercise = |s: &mut Session| {
        let trigger = s.vm_pause_handle().unwrap();
        RETIRED.with_borrow_mut(Vec::clear);
        let wait=s.eval_request(r#"Print["opening"];WithCleanup[TestOuter[TestInner[{InputString["first"],InputString["second"],suffix=1}]],cleanup=7]"#).unwrap_err();
        assert_eq!(wait.prints, ["opening"]);
        assert!(
            matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt=="first")
        );
        trigger.request_pause();
        let stop = s.resume_eval_request_with_input(PREFIX).unwrap_err();
        assert_eq!(stop.error, SessionRequestError::Paused);
        assert_eq!(parked(s).prefix, 1);
        let next = s.resume_paused_vm_request(false).unwrap_err();
        assert!(
            matches!(next.error,SessionRequestError::InputRequired{request} if request.prompt=="second")
        );
        s.assert_maintained_memory_accounting();
        s.request_cancel_handle().cancel();
        let done = s.resume_eval_request_with_input(Unread).unwrap();
        // A resumable report includes the prefix, not just this segment.
        assert_eq!(
            done.prints,
            ["opening"],
            "pre-prompt output must occur exactly once"
        );
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(RETIRED.take(), [input, inner, outer]);
        assert_eq!(s.engine.active_bytes(), 0);
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
        assert_eq!(
            s.eval_request("{suffix,cleanup}").unwrap().value,
            s.lower_text("{suffix,7}").unwrap()
        );
    };
    s.with_vm_events(outer, hooks, |s| {
        s.with_vm_events(inner, hooks, |s| s.with_vm_events(input, hooks, exercise))
    });
}

#[test]
fn reinstalling_the_same_function_does_not_restore_a_parked_grant() {
    let mut s = session();
    let wait = s
        .eval_request("Map[Function[x,(InputString[];wrote=x)],{1}]")
        .unwrap_err();
    assert!(matches!(
        wait.error,
        SessionRequestError::InputRequired { .. }
    ));
    s.register_vm_fixture(map_spec());
    let err = s.resume_eval_request_with_input("x").unwrap_err();
    assert!(
        matches!(err.error, SessionRequestError::Other{message} if message.contains("stale VM binding for Map"))
    );
    assert_eq!(
        s.eval_request("wrote").unwrap().value,
        Expr::symbol("wrote")
    );
}

#[test]
fn observer_unwind_restores_only_a_still_installed_generation() {
    let mut s = session();
    let other = session();
    let name = Symbol::system("Map");
    let hooks = Hooks {
        inspect: tally,
        issue: None,
    };
    s.with_vm_events(name, hooks, |s| {
        let parent = s.vm_event_key(name).unwrap();
        assert!(other.vm_observer(parent).is_none());
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            s.with_vm_events(name, hooks, |s| {
                assert_ne!(s.vm_event_key(name), Some(parent));
                panic!("deliberate nested unwind");
            })
        }));
        assert!(panic.is_err());
        assert_eq!(s.vm_event_key(name), Some(parent));
        s.with_vm_events(name, hooks, |s| s.register_builtin(map_spec()));
        assert_eq!(s.vm_event_key(name), None);
    });
}

#[test]
fn canonical_iterator_uses_the_same_trips_as_the_real_fixture_handler() {
    for vm in [false, true] {
        let mut s = if vm {
            session()
        } else {
            let mut s = Session::new();
            s.engine = crate::runtime::vm::Engine::WALKER;
            s
        };
        test_builtins::register_test_control_builtins(&mut s);
        assert_eq!(s.engine.enabled(), vm);
        s.eval_request("hits=0").unwrap();
        let run = |s: &mut Session| {
            let value = s
                .eval_request("Table[(hits=hits+1;i),{i,3}]")
                .unwrap()
                .value;
            assert_eq!(value, s.lower_text("{1,2,3}").unwrap());
            assert_eq!(
                s.eval_request("hits").unwrap().value,
                Expr::small_integer(3)
            );
        };
        if vm {
            CALLS.set([0; 3]);
            s.with_vm_events(
                Symbol::system("Table"),
                Hooks {
                    inspect: tally,
                    issue: None,
                },
                run,
            );
            assert_eq!(CALLS.get(), [1, 3, 0]);
        } else {
            run(&mut s);
        }
    }
}

#[test]
fn denied_ordinary_prepares_its_source_but_denied_held_skips_bounds() {
    let mut s = session();
    let table = s
        .builtin_dispatch_spec_for_symbol(&Symbol::system("Table"))
        .unwrap();
    s.register_vm_fixture(table.with_capability(Capability::FileRead));
    s.register_vm_fixture(map_spec().with_capability(Capability::FileRead));
    s.set_capability_policy(CapabilityPolicy::allow([Capability::Pure]));
    for (name, source, builds) in [
        ("Table", "Table[(body=1),{i,(bounds=1)}]", 0),
        ("Map", "Map[Function[x,(body=x)],(seen=1;{3})]", 1),
    ] {
        CALLS.set([0; 3]);
        s.with_vm_events(
            Symbol::system(name),
            Hooks {
                inspect: tally,
                issue: None,
            },
            |s| {
                let denied = s.eval_request(source).unwrap();
                assert_eq!(denied.value, Expr::system_symbol("$Failed"));
                assert!(!denied.messages.is_empty());
                assert_eq!(CALLS.get(), [builds, 0, 0]);
            },
        );
    }
    assert_eq!(
        s.eval_request("{bounds,body,seen}").unwrap().value,
        s.lower_text("{bounds,body,1}").unwrap()
    );
}

#[test]
fn internal_discard_is_not_an_externally_armed_input() {
    let mut s = session();
    let inspect = |s: &Session, _: Symbol, event: Event<'_>| {
        use crate::runtime::suspension::AbandonReason::CheckpointRollbackDiscard;
        let mut n = CALLS.get();
        match event {
            Event::RetiringInput(req, reason) => {
                assert_eq!(reason, CheckpointRollbackDiscard);
                assert_eq!(s.pending_input_request(), Some(req));
                n[0] += 1;
            }
            Event::Retired(reason) => {
                assert_eq!(reason, CheckpointRollbackDiscard);
                n[1] += 1;
            }
            Event::Armed(_) => n[2] += 1,
            _ => (),
        };
        CALLS.set(n);
    };
    CALLS.set([0; 3]);
    s.with_vm_events(
        Symbol::system("InputString"),
        Hooks {
            inspect,
            issue: None,
        },
        |s| {
            assert_eq!(
                s.eval_request("ValueQ[InputString[]]").unwrap().value,
                Expr::system_symbol("True")
            );
            assert!(s.pending_input_request().is_none());
            assert_eq!(CALLS.get(), [1, 1, 0]);
        },
    );
}

struct Unread;
impl From<Unread> for String {
    fn from(_: Unread) -> String {
        panic!("retired owner consumed host input")
    }
}

#[test]
fn expired_owner_does_not_convert_or_deliver_a_reply() {
    for native in [false, true] {
        let mut s = session();
        let wait = if native {
            s.register_vm_test_callback(BuiltinSpec::ordinary(
                "TestDirectInput",
                "real tail",
                |s, _, _| s.eval_input_string(&[]),
                MemoryGrowthContract::Delegated,
            ));
            s.eval_request("TestDirectInput[];suffix=1")
        } else {
            s.eval_request("InputString[];suffix=1")
        };
        assert!(matches!(
            wait.unwrap_err().error,
            SessionRequestError::InputRequired { .. }
        ));
        // Expire the real deadline without racing a sleep against the compiler.
        s.current_time_deadline = Some(std::time::Instant::now());
        let done = s.resume_eval_request_with_input(Unread).unwrap();
        assert_eq!(
            done.termination,
            Some(EvalTerminationReason::TimeConstraint)
        );
        s.current_time_deadline = None;
        assert_eq!(
            s.eval_request("suffix").unwrap().value,
            Expr::symbol("suffix")
        );
    }
}

#[test]
fn late_registration_cannot_rescue_a_negative_preparation_decision() {
    let mut s = session();
    s.register_vm_test_callback(BuiltinSpec::ordinary(
        "InstallProbe",
        "",
        |s, _, _| {
            s.register_vm_test_callback(BuiltinSpec::ordinary(
                "TestOnceAbsent",
                "",
                |_, _, _| Ok(Expr::small_integer(41)),
                MemoryGrowthContract::NonAmplifying,
            ));
            Ok(Expr::small_integer(3))
        },
        MemoryGrowthContract::Delegated,
    ));
    let err = s
        .eval_request("System`TestOnceAbsent[InstallProbe[],side=1]")
        .unwrap_err();
    assert!(
        matches!(err.error,SessionRequestError::Other{message} if message.contains("stale VM binding for TestOnceAbsent"))
    );
    assert_eq!(s.eval_request("side").unwrap().value, Expr::symbol("side"));
    assert_eq!(
        s.eval_request("TestOnceAbsent[]").unwrap().value,
        Expr::small_integer(41)
    );
}

#[test]
fn actual_driver_invoke_and_child_issue_are_different_events() {
    use crate::runtime::vm::feedback::{Cursor, Step};
    let mut s = session();
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "Select",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native Select"),
        MemoryGrowthContract::Delegated,
    ));
    s.install_vm_feedback_driver(|_, _, _, cursor, answer| match cursor {
        Cursor::Start => {
            *cursor = Cursor::Tail;
            Ok(Step::Evaluate(Expr::call(
                Expr::system_symbol("InputString"),
                vec![],
            )))
        }
        Cursor::Tail => Ok(Step::Return(answer.unwrap())),
        _ => panic!("unexpected driver phase"),
    });
    let inspect = |_: &Session, _: Symbol, event: Event<'_>| {
        let mut counts = CALLS.get();
        match event {
            Event::DriverCallback => counts[0] += 1,
            Event::ChildIssue(call) => {
                assert!(
                    matches!(call,Expr::Call{head,..} if crate::runtime::is_system_symbol_name(head,"InputString"))
                );
                counts[1] += 1;
            }
            Event::Callback => counts[2] += 1,
            _ => (),
        };
        CALLS.set(counts);
    };
    CALLS.set([0; 3]);
    s.with_vm_events(
        Symbol::system("Select"),
        Hooks {
            inspect,
            issue: None,
        },
        |s| {
            assert!(matches!(
                s.eval_request("Select[{1},True]").unwrap_err().error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(CALLS.get(), [1, 1, 0]);
            assert_eq!(
                s.resume_eval_request_with_input("yes").unwrap().value,
                Expr::string("yes")
            );
            assert_eq!(CALLS.get(), [2, 1, 0]);
        },
    );
}

#[test]
fn replacement_during_body_entry_cannot_issue_the_old_tail() {
    fn reinstall(s: &mut Session, _: Symbol, event: Event<'_>) {
        if matches!(event, Event::Entered) {
            s.register_builtin(map_spec());
        }
    }
    let mut s = session();
    s.with_vm_events(Symbol::system("Map"),Hooks{inspect:tally,issue:Some(reinstall)},|s| {
        let err=s.eval_request("Map[Function[x,(side=x;InputString[])],{1}]").unwrap_err();
        assert!(matches!(err.error, SessionRequestError::Other{message} if message.contains("binding changed during VM observer callback")));
        assert!(s.pending_input_request().is_none());
        assert_eq!(s.eval_request("side").unwrap().value,Expr::symbol("side"));
    });
}

#[test]
fn structural_first_uses_its_own_tail_on_both_engines() {
    for vm in [false, true] {
        let mut s = if vm {
            session()
        } else {
            let mut s = Session::new();
            s.engine = crate::runtime::vm::Engine::WALKER;
            s
        };
        assert_eq!(s.engine.enabled(), vm);
        test_builtins::register_test_first_builtin(&mut s);
        let wait = s
            .eval_request(r#"First[Hold[InputString["child"]]]"#)
            .unwrap_err();
        assert!(
            matches!(wait.error,SessionRequestError::InputRequired{request} if request.prompt=="child")
        );
        assert_eq!(
            s.resume_eval_request_with_input("ok").unwrap().value,
            Expr::string("ok")
        );
        // Canonical First would use the default; the structural double never does.
        let source = "First[{},side=1]";
        assert_eq!(
            s.eval_request(source).unwrap().value,
            s.lower_text(source).unwrap()
        );
        assert_eq!(s.eval_request("side").unwrap().value, Expr::symbol("side"));
    }
}
