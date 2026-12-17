//! Test observers at distinct turn, opcode-fetch and frame-issue sites.
use super::{Code, Session};
use crate::runtime::vm::bytecode::{Block, Instruction};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Event {
    Turn,
    Fetch(usize),
    Issue(usize),
}

pub(in crate::runtime) type AfterSimple = fn(&mut Session, usize, usize, &Instruction);

/// Expose the stopped machine before the request driver unwinds its callers.
pub(in crate::runtime::vm) fn run_to_boundary(
    machine: &mut super::Machine,
    session: &mut Session,
    profile: &mut crate::runtime::vm::profile::Active,
) -> Result<rum_core::Expr, super::EvalError> {
    machine.run(session, 0, profile)
}

thread_local! {
    pub(in crate::runtime::vm) static POLL_HOOK: Cell<Option<fn(&Session)>> = const { Cell::new(None) };
    pub(in crate::runtime) static OBSERVE: Cell<Option<fn(Event)>> = const { Cell::new(None) };
    pub(in crate::runtime) static AFTER_SIMPLE: Cell<Option<AfterSimple>> = const { Cell::new(None) };
}

pub(super) fn record(event: Event) {
    if let Some(observe) = OBSERVE.get() {
        observe(event);
    }
}

pub(super) fn after_simple(session: &mut Session, pc: usize, offset: usize, op: &Instruction) {
    if let Some(after) = AFTER_SIMPLE.get() {
        after(session, pc, offset, op);
    }
}

/// A test observer may inspect compact frames and per-turn roots; shortcuts
/// that would skip those observable frames decline while one is installed.
pub(in crate::runtime::vm) fn observing_turns() -> bool {
    let turn = TURN_OBSERVER.with(|slot| {
        let observer = slot.take();
        let active = observer.is_some();
        slot.set(observer);
        active
    });
    turn || OBSERVE.get().is_some() || AFTER_SIMPLE.get().is_some()
}

impl Code {
    pub(in crate::runtime) fn dispatch_position(&self) -> (usize, usize, usize, usize) {
        (self.block, self.pc, self.last_pc, self.next_completion)
    }
}

// Observe the actual subscript, including a caller re-indexing a returned
// (block, pc). Mutable subscripts patch branch destinations during emission.
impl std::ops::Index<usize> for Block {
    type Output = Instruction;

    fn index(&self, pc: usize) -> &Instruction {
        let instruction = &self.code[pc];
        record(Event::Fetch(pc));
        instruction
    }
}

impl std::ops::IndexMut<usize> for Block {
    fn index_mut(&mut self, pc: usize) -> &mut Instruction {
        &mut self.code[pc]
    }
}

type TurnObserver =
    Box<dyn FnMut(&mut super::Machine, &mut Session) -> Result<(), super::EvalError>>;

thread_local! {
    static TURN_OBSERVER: Cell<Option<TurnObserver>> = const { Cell::new(None) };
}

pub(super) fn observe_turn(
    m: &mut super::Machine,
    s: &mut Session,
) -> Result<(), super::EvalError> {
    let Some(mut observer) = TURN_OBSERVER.take() else {
        return Ok(());
    };
    let result = observer(m, s);
    TURN_OBSERVER.set(Some(observer));
    result
}

pub(in crate::runtime) fn with_turn_observer<R>(
    observer: TurnObserver,
    run: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<TurnObserver>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TURN_OBSERVER.set(self.0.take());
        }
    }
    let _restore = Restore(TURN_OBSERVER.replace(Some(observer)));
    run()
}

impl super::Machine {
    pub(in crate::runtime) fn native_operand_base(&self) -> Option<usize> {
        self.frames.iter().rev().find_map(|frame| match frame {
            super::Frame::NativeReturn(slot) => Some(slot.base),
            _ => None,
        })
    }
}
