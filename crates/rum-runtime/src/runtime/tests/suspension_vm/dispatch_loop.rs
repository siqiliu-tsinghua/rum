use super::*;
use crate::runtime::vm::{
    bytecode::Instruction,
    machine::probe::{AFTER_SIMPLE, AfterSimple},
};
use std::cell::Cell;
use std::time::Instant;

mod interrupts;
mod observation;
mod resources;

mod selection;

struct Probe(Option<AfterSimple>);

impl Probe {
    fn install(after: AfterSimple) -> Self {
        Self(AFTER_SIMPLE.replace(Some(after)))
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        AFTER_SIMPLE.set(self.0);
    }
}

fn machine(s: &mut Session, source: &str) -> Machine {
    let expr = s.lower_text(source).unwrap();
    Machine::new(s, expr).unwrap()
}

fn bare(s: &Session, instructions: Vec<Instruction>) -> Machine {
    let mut m = Machine::new(s, Expr::small_integer(0)).unwrap();
    *m.program.blocks[m.program.entry] = instructions;
    m
}

const BRANCH_INPUT: &str = r#"CompoundExpression[Print["before"],
    If[False,CompoundExpression[InputString["skipped"],2],
        CompoundExpression[1,CompoundExpression[2,3]]],
    InputString[],Print["after"],finish[9]]"#;

#[derive(Debug, PartialEq, Eq)]
enum StopPhase {
    BeforeInstruction,
    Input(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Stop {
    position: (usize, usize, usize, usize),
    phase: StopPhase,
    prints: Vec<String>,
}

fn stops(checked: bool) -> Vec<Stop> {
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    s.eval_request("finish[x_]:=(InputString[x];x)").unwrap();
    if checked {
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
    }
    let mut m = machine(&mut s, BRANCH_INPUT);
    s.vm_pause_handle().unwrap().request_pause();
    let mut stops = Vec::new();
    let mut prompts = Vec::new();
    loop {
        let result = m.run_until_input(&mut s);
        let phase = match result {
            Err(EvalError::VmPaused) => StopPhase::BeforeInstruction,
            Err(EvalError::InputRequired { request }) => {
                let expected = ["", "9"].get(prompts.len()).copied();
                prompts.push(request.prompt.clone());
                assert_eq!(
                    Some(request.prompt.as_str()),
                    expected,
                    "unexpected or replayed prompts: {prompts:?}"
                );
                assert!(m.values.is_empty(), "parked operand stack: {:?}", m.values);
                m.values
                    .push(s.resume_suspended_evaluation("reply").unwrap());
                s.vm_pause_handle().unwrap().request_pause();
                StopPhase::Input(request.prompt)
            }
            Ok(value) => {
                assert_eq!(value, Expr::small_integer(9));
                assert_eq!(prompts, ["", "9"]);
                assert_eq!(s.prints(), ["before", "after"]);
                assert!(m.frames.is_empty());
                break;
            }
            Err(e) => panic!("unexpected stop {e:?}"),
        };
        let Some(Frame::Code(code)) = m.frames.last() else {
            panic!("expected compiled site")
        };
        stops.push(Stop {
            position: code.dispatch_position(),
            phase,
            prints: s.prints().iter().cloned().collect(),
        });
        assert!(stops.len() < 64);
        s.engine.resume_step(true);
    }
    stops
}

#[test]
fn stepped_branch_completions_and_input_keep_every_site_and_effect() {
    let checked = stops(true);
    let fast = stops(false);
    assert_eq!(fast, checked);
    let caller = [
        0, 1, 2, 3, 4, 5, 6, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24, 24, 25, 26, 27, 28, 29,
    ];
    let callee = [0, 1, 2, 3, 3, 4];
    let expected: Vec<_> = caller
        .map(|pc| (0, pc))
        .into_iter()
        .chain(callee.map(|pc| (1, pc)))
        .collect();
    assert_eq!(
        fast.iter()
            .map(|stop| (stop.position.0, stop.position.1))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        fast[7].position,
        (0, 13, 6, 1),
        "jump drained the skipped end"
    );
    assert_eq!(
        fast[14].position,
        (0, 20, 19, 3),
        "both coincident ends preceded this stop"
    );
    assert_eq!(
        fast[17].position,
        (0, 24, 23, 3),
        "input PC already advanced"
    );
    assert_eq!(fast[17].phase, StopPhase::Input(String::new()));
    assert_eq!(fast[18].position, fast[17].position);
    assert_eq!(fast[18].phase, StopPhase::BeforeInstruction);
    assert_eq!(fast[27].phase, StopPhase::Input("9".into()));
    assert_eq!(fast[27].position, (1, 3, 2, 0));
    assert_eq!(fast[28].position, fast[27].position);
}

#[test]
fn borrowed_frame_executes_the_fast_set_and_preserves_the_logical_prefix() {
    use crate::runtime::vm::guest::Op;
    thread_local! {
        static ISSUES: std::cell::RefCell<Vec<(&'static str, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut s = vm_session();
    test_builtins::register_test_control_builtins(&mut s);
    s.register_builtin(BuiltinSpec::ordinary_with_hold(
        "And",
        "",
        HoldAttribute::HoldAll,
        |_, _, _| panic!("entered native logical loop"),
        MemoryGrowthContract::NonAmplifying,
    ));
    s.bind_core_vm_builtins();
    let _probe = Probe::install(|_, _, offset, op| {
        let name = match op {
            Instruction::Push(_) => "push",
            Instruction::Local(_) => "local",
            Instruction::Discard => "discard",
            Instruction::Jump(_) => "jump",
            Instruction::Branch(_) => "branch",
            Instruction::Guest(Op::Literal(_)) => "literal",
            Instruction::Guest(Op::FinishCall(_)) => "finish",
            Instruction::LogicOperand(..) => "logic",
            other => panic!("unexpected simple opcode {other:?}"),
        };
        ISSUES.with_borrow_mut(|issues| issues.push((name, offset)));
    });
    let done = s
        .eval_request(
            r#"f[x_]:=(1;{77,x,And[unknown,x,InputString[]]});
        If[True,WithCleanup[(1;2;3),Null],InputString[]]; f[False]"#,
        )
        .unwrap();
    assert_eq!(done.value, s.lower_text("{77,False,False}").unwrap());
    let issues = ISSUES.take();
    for name in [
        "push", "local", "discard", "jump", "branch", "literal", "finish", "logic",
    ] {
        assert!(
            issues.iter().any(|(op, _)| *op == name),
            "missing {name}: {issues:?}"
        );
    }
    assert!(issues.iter().any(|(_, offset)| *offset >= 2));
    let unknown = "If[unknown,11,22]";
    assert_eq!(
        s.eval_request(unknown).unwrap().value,
        s.lower_text(unknown).unwrap()
    );
}
