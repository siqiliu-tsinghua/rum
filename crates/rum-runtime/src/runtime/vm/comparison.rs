//! Pair cursors retain the partial ordering, membership or count inside the
//! installed stdlib state. Exactly one operand slot belongs to a pending call.
use super::{
    error,
    feedback::Step,
    reconstruct::library::{self, Cursor, Next},
};
use crate::runtime::{
    EvalError, Session,
    kernel_api::{FrameRootTrace, FrameRootVisitor},
};
use rum_core::{Expr, SharedArgs, Symbol};

pub const FAMILY: &[&str] = &[
    "Complement",
    "ContainsAll",
    "ContainsAny",
    "ContainsExactly",
    "ContainsNone",
    "ContainsOnly",
    "DeleteDuplicates",
    "DisjointQ",
    "DuplicateFreeQ",
    "IntersectingQ",
    "Intersection",
    "KeySort",
    "KeySortBy",
    "LexicographicOrder",
    "OrderedQ",
    "ReverseSort",
    "Sort",
    "SortBy",
    "SubsetQ",
    "Tally",
    "Union",
];

#[derive(rum_derive::FrameRootTrace)]
enum Phase {
    Start(Symbol, SharedArgs),
    Cursor(Box<dyn Cursor>, bool),
    Tail,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Comparison {
    base: usize,
    phase: Phase,
}

impl Comparison {
    pub(super) fn new(name: Symbol, args: SharedArgs, base: usize) -> Self {
        Self {
            base,
            phase: Phase::Start(name, args),
        }
    }

    pub(super) fn advance(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
    ) -> Result<Step, EvalError> {
        let waiting = matches!(self.phase, Phase::Cursor(_, true) | Phase::Tail);
        if values.len().checked_sub(self.base) != Some(usize::from(waiting)) {
            return Err(error("invalid comparison result slot"));
        }
        let answer = if waiting { values.pop() } else { None };
        let next = match std::mem::replace(&mut self.phase, Phase::Tail) {
            Phase::Start(name, args) => s
                .engine
                .library
                .ok_or_else(|| error("missing stdlib comparison driver"))?(
                s, name, args
            )?,
            Phase::Cursor(c, _) => c.advance(s, answer)?,
            Phase::Tail => {
                return answer
                    .map(Step::Return)
                    .ok_or_else(|| error("missing comparison return"));
            }
        };
        Ok(match next {
            Next::Done(value) => Step::Return(value),
            Next::Tail(call) => Step::Evaluate(call),
            Next::Run(c) => {
                self.phase = Phase::Cursor(c, false);
                Step::Continue
            }
            Next::Call(call, c) => {
                self.phase = Phase::Cursor(c, true);
                Step::Evaluate(call)
            }
        })
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        if let Phase::Cursor(c, _) = &self.phase {
            library::visit(c.as_ref(), v);
        }
    }
}
