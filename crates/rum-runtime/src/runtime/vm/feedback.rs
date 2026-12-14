//! Data crossing the opt-in stdlib/VM boundary. The installed driver takes one
//! answer and returns one guest call or a final value. It never evaluates a call.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session};
use rum_core::{Expr, SharedArgs, Symbol};

pub const FAMILY: &[&str] = &[
    "Accumulate",
    "AllTrue",
    "AnyTrue",
    "Differences",
    "Dot",
    "FixedPoint",
    "FixedPointList",
    "Fold",
    "FoldList",
    "FoldPair",
    "FoldWhile",
    "LengthWhile",
    "MatrixQ",
    "Nest",
    "NestList",
    "NestWhile",
    "NestWhileList",
    "NoneTrue",
    "Select",
    "SelectFirst",
    "SelectPositions",
    "SequenceFold",
    "SequenceFoldList",
    "TakeWhile",
    "VectorQ",
];

pub enum Step {
    Continue,
    Evaluate(Expr),
    Return(Expr),
}

pub type Driver =
    fn(&mut Session, Symbol, &SharedArgs, &mut Cursor, Option<Expr>) -> Result<Step, EvalError>;

#[derive(rum_derive::FrameRootTrace)]
pub enum Cursor {
    Start,
    Batch(Option<Box<dyn super::reconstruct::library::Cursor>>),
    Tail,
    Fold(Fold),
    Predicate(Predicate),
    Differences(Differences),
    Dot(Dot),
}

#[derive(rum_derive::FrameRootTrace)]
pub enum Phase {
    Step,
    Predicate,
    Project,
    Tail,
}

#[derive(rum_derive::FrameRootTrace)]
pub struct Fold {
    pub function: Expr,
    pub secondary: Option<Expr>,
    pub items: SharedArgs,
    pub index: usize,
    pub end: usize,
    pub implicit_limit: bool,
    pub current: Option<Expr>,
    pub history: Vec<Expr>,
    pub width: usize,
    pub stride: usize,
    pub tail: isize,
    pub phase: Phase,
    pub output: Option<Expr>,
}

#[derive(rum_derive::FrameRootTrace)]
pub struct Predicate {
    pub items: SharedArgs,
    pub index: usize,
    pub limit: usize,
    pub selected: Vec<Expr>,
    pub unknown: bool,
}

#[derive(rum_derive::FrameRootTrace)]
pub struct Differences {
    pub row: Vec<Expr>,
    pub prefix: Vec<Expr>,
    pub order: usize,
}

#[derive(rum_derive::FrameRootTrace)]
pub struct Dot {
    pub operand: usize,
    pub head: Expr,
    pub left: Vec<Expr>,
    pub right: Vec<Expr>,
    pub shape: Vec<usize>,
    pub width: usize,
    pub columns: usize,
    pub cells: usize,
    pub terms: Vec<Expr>,
    pub output: Vec<Expr>,
    pub reducing: bool,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Feedback {
    pub name: Symbol,
    pub args: SharedArgs,
    pub base: usize,
    pub cursor: Cursor,
    pub awaiting_answer: bool,
}

impl Feedback {
    pub(super) fn advance(
        &mut self,
        session: &mut Session,
        values: &mut Vec<Expr>,
    ) -> Result<Step, EvalError> {
        let driver = session
            .engine
            .feedback
            .ok_or_else(|| super::error("missing stdlib feedback driver"))?;
        if values.len().checked_sub(self.base) != Some(usize::from(self.awaiting_answer)) {
            return Err(super::error("invalid feedback return slot"));
        }
        #[cfg(test)]
        session.vm_issue_event(self.name, super::oracle::Event::DriverCallback)?;
        let answer = if self.awaiting_answer {
            values.pop()
        } else {
            None
        };
        let step = driver(session, self.name, &self.args, &mut self.cursor, answer)?;
        // These phases request a callback, not construction of guest data.
        // A scalar ownvalue can head data but cannot serve as a function.
        // Validate the actual request (an empty fold may never issue one).
        if let Step::Evaluate(Expr::Call { head, .. }) = &step {
            if matches!(self.cursor, Cursor::Fold(_) | Cursor::Predicate(_))
                && crate::runtime::expr_is_self_evaluating_atom(head)
            {
                return Err(super::error("unsupported computed head"));
            }
        }
        self.awaiting_answer = matches!(step, Step::Evaluate(_));
        Ok(step)
    }

    pub(super) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        fn vector<T>(v: &Vec<T>, visitor: &mut dyn FrameRootVisitor) {
            visitor.visit_vm_capacity(v.capacity(), size_of::<T>());
        }
        visitor.visit_vm_capacity(1, size_of::<Self>());
        super::resources::visit_args(&self.args, visitor);
        match &self.cursor {
            Cursor::Start | Cursor::Tail => (),
            Cursor::Batch(Some(cursor)) => {
                super::reconstruct::library::visit(cursor.as_ref(), visitor)
            }
            Cursor::Batch(None) => (),
            Cursor::Fold(f) => {
                super::resources::visit_args(&f.items, visitor);
                vector(&f.history, visitor);
            }
            Cursor::Predicate(p) => {
                super::resources::visit_args(&p.items, visitor);
                vector(&p.selected, visitor);
            }
            Cursor::Differences(d) => {
                vector(&d.row, visitor);
                vector(&d.prefix, visitor);
            }
            Cursor::Dot(d) => {
                vector(&d.left, visitor);
                vector(&d.right, visitor);
                vector(&d.shape, visitor);
                vector(&d.terms, visitor);
                vector(&d.output, visitor);
            }
        }
    }
}
