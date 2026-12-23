//! A discarded result has no receiving operand beyond its own call.
//! The producer has already identified the failure. The existing VM
//! changed-pass decision is used only to prove no pass can intervene
//! between that producer and the discard. Leave charging, tracing and
//! the FinishCall instruction itself exactly where they are.
use super::*;
use crate::runtime::vm::{bytecode::Instruction, control::CallComparison, guest::Op, scope::Phase};

impl Machine {
    #[inline(never)]
    pub(in crate::runtime::vm) fn record_failure(&mut self, s: &Session, value: &Expr) {
        if !self.discard_after_completion(value) {
            record(
                &mut self.state,
                s,
                self.frames.len() + 1,
                self.values.len(),
                value,
            );
        }
    }

    fn discard_after_completion(&self, value: &Expr) -> bool {
        let Some((Frame::Code(code), parents)) = self.frames.split_last() else {
            return false;
        };
        let block = &self.program.blocks[code.block];
        let Some(Instruction::Guest(Op::FinishCall(source))) = block.get(code.pc) else {
            return false;
        };
        // A terminal instruction can still have a pending enclosing
        // completion at the very same program counter (e.g. x; Part[...]).
        // Such a changed answer gets another pass before the discard.
        if !code.locals.is_empty()
            || block
                .completions
                .get(code.next_completion)
                .is_some_and(|(_, end, _)| *end <= code.pc + 1)
        {
            return false;
        }
        let discard = match block.get(code.pc + 1) {
            Some(Instruction::Discard) => true,
            None => match parents.last() {
                None => true,
                Some(Frame::Scope(scope)) => matches!(&scope.phase, Phase::Iterator(iter)
                    if iter.awaiting_body() && iter.collected_position().is_none()),
                _ => false,
            },
            _ => false,
        };
        discard
            && matches!(
                CallComparison::compare(&source.expr, value),
                CallComparison::Equal
            )
    }
}
