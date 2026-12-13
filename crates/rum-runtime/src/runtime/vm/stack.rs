//! Recover the guest nesting that a linear bytecode block compiles inline.
use super::bytecode::{Block, Instruction};
use super::control::Held;
use super::frames::Frame;
use super::machine::Machine;
use crate::runtime::{Session, should_track_evaluation_cycle, system_expr};
use rum_core::Expr;

impl Block {
    pub(super) fn index_arguments(&mut self) -> usize {
        let mut ends = Vec::new();
        let mut max = 0;
        for (pc, instruction) in self.code.iter().enumerate() {
            while ends.last().is_some_and(|&end| end <= pc) {
                ends.pop();
            }
            if let Instruction::Guest(
                super::guest::Op::PrepareArguments(_, end) | super::guest::Op::ResolveBuild(end),
            ) = instruction
            {
                if *end > pc + 1 {
                    ends.push(*end);
                    max = max.max(ends.len());
                }
            }
            if !ends.is_empty() {
                self.operand_depths.resize(pc + 1, 0);
                self.operand_depths[pc] = ends.len();
            }
        }
        max
    }
}

impl Machine {
    pub(super) fn inline_depth(&self) -> usize {
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                Frame::Code(code) => self.program.blocks[code.block]
                    .operand_depths
                    .get(code.last_pc),
                _ => None,
            })
            .sum()
    }

    pub(super) fn guest_stack(&self, s: &Session) -> Expr {
        let mut visible: Vec<_> = s.evaluation_stack.iter().map(|e| e.expr.clone()).collect();
        for frame in &self.frames {
            if let Frame::Code(code) = frame {
                let block = &self.program.blocks[code.block];
                let mut include = |source: &Expr| {
                    let expr = Held::instantiate_source(source, &block.parameters, &code.locals);
                    if should_track_evaluation_cycle(&expr) {
                        visible.push(expr);
                    }
                };
                if let Some(root) = &block.root {
                    include(root);
                }
                for (start, end, source) in block.sources.iter().rev() {
                    if *start <= code.last_pc && code.last_pc < *end {
                        include(source);
                    }
                }
                if let Some(Instruction::Push(expr @ Expr::Atom(rum_core::Atom::Symbol(_)))) =
                    block.get(code.last_pc)
                {
                    visible.push(expr.clone());
                }
            }
        }
        visible.pop();
        Expr::call(
            system_expr("List"),
            visible
                .into_iter()
                .map(|e| Expr::call(system_expr("Hold"), vec![e]))
                .collect(),
        )
    }
}
