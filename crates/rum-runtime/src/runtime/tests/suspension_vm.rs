use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::{frames::Frame, machine::Machine};
use std::collections::HashSet;
use std::mem::discriminant;

fn vm_session() -> Session {
    let mut session = Session::new_suspension_vm();
    test_builtins::register_test_vm_template_builtins(&mut session);
    // The runtime crate has no stdlib dependency. Its Map instruction must
    // drive the callback itself. The session/trace tests install the real spec.
    for name in ["Map", "Scan"] {
        session.register_builtin(BuiltinSpec::ordinary(
            name,
            "",
            |_, _, _| panic!("Map entered a native callback loop"),
            MemoryGrowthContract::Incremental,
        ));
    }
    session.bind_core_vm_builtins();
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
    for source in [
        "f[x_Integer] := x",
        "f[x__, y_] := x",
        "Map[g,{1}]",
        "Table[x,{x,2}]",
        "Plus[1,x]",
        "Scan[Function[x,x], 1]",
    ] {
        let failure = session.eval_request(source).unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::Other {message} if message.starts_with("suspension VM:")),
            "{source}"
        );
    }
}
