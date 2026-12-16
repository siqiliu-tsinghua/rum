//! LLVM coverage points for the three C4 local readers. Record the pending
//! consumer at an input boundary, then match it when the operand is read.
//! A pause in argument preparation must not count a reader created later.
use super::super::{bytecode::Instruction, frames::Frame, guest::Op, machine::Machine};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::runtime::vm) enum Reader {
    // Block and next branch instruction.
    If(usize, usize),
    // Operand base and index in the reconstruction work stack.
    Switch(usize, usize),
    ArrayRank(usize, usize),
}

thread_local! {
    static PENDING: Cell<Option<Reader>> = const { Cell::new(None) };
}

pub(in crate::runtime::vm) struct Restore(Option<Reader>);
impl Drop for Restore {
    fn drop(&mut self) {
        PENDING.set(self.0);
    }
}

pub(in crate::runtime::vm) fn enter(input: bool, machine: &Machine) -> Restore {
    let pending = if input {
        machine.frames.iter().rev().find_map(|frame| match frame {
            Frame::Reconstruct(cursor) => cursor.pending_local_reader(),
            Frame::Code(code) => {
                let block = machine.program.blocks.get(code.block)?;
                let mut pc = code.pc;
                while matches!(
                    block.get(pc),
                    Some(
                        Instruction::Guest(Op::ParseReply)
                            | Instruction::Guard(..)
                            | Instruction::TracePass(_)
                    )
                ) {
                    pc += 1;
                }
                matches!(block.get(pc), Some(Instruction::Branch(_)))
                    .then_some(Reader::If(code.block, pc))
            }
            _ => None,
        })
    } else {
        None
    };
    Restore(PENDING.replace(pending))
}

pub(in crate::runtime::vm) fn consumed(reader: Reader) {
    if PENDING.get() == Some(reader) {
        match reader {
            Reader::If(..) => returned_if(),
            Reader::Switch(..) => returned_switch(),
            Reader::ArrayRank(..) => returned_array_q(),
        }
        PENDING.set(None);
    }
}

// Each point needs a separate profile record. scripts/check-vm-local-resumes.py
// checks all three entry counters, including both off-target zeros.
#[inline(never)]
fn returned_if() {
    assert!(matches!(PENDING.get(), Some(Reader::If(..))));
}
#[inline(never)]
fn returned_switch() {
    assert!(matches!(PENDING.get(), Some(Reader::Switch(..))));
}
#[inline(never)]
fn returned_array_q() {
    assert!(matches!(PENDING.get(), Some(Reader::ArrayRank(..))));
}
