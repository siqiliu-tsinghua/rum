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

thread_local! {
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
