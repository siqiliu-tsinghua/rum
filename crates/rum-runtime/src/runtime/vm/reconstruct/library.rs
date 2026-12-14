//! Standard-library traversal state. Each transition owns its partial result
//! and requests at most one child evaluation on the VM operand stack.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::vm::{error, feedback::Step};
use crate::runtime::{EvalError, Session};
use rum_core::{Expr, SharedArgs, Symbol};

mod options;
pub(in crate::runtime::vm) use options::Plan;

/// A canonical option reader validates its own ordinary arguments before
/// transferring a typed callback. Other cursors use the installed driver.
pub(super) fn driver(s: &Session, name: Symbol) -> Option<Driver> {
    if super::super::routes::OPTION_LIBRARY.contains(&name.name()) {
        Some(options::start)
    } else {
        s.engine.library
    }
}

pub type Result = std::result::Result<Next, EvalError>;
pub type Driver = fn(&mut Session, Symbol, SharedArgs) -> Result;

pub trait Cursor: FrameRootTrace + Send + Sync {
    fn advance(self: Box<Self>, session: &mut Session, answer: Option<Expr>) -> Result;
    fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor);
}

pub enum Next {
    Done(Expr),
    Tail(Expr),
    Call(Expr, Box<dyn Cursor>),
    Run(Box<dyn Cursor>),
}

/// String matches always supply an atomic candidate, so there is no option
/// pattern scope. Bind their guards with the kernel's definition-guard rules.
pub fn guard_with_bindings(guard: &Expr, bindings: &crate::runtime::SymbolExprMap) -> Expr {
    crate::runtime::substitute_bindings(guard, bindings)
}

pub(in crate::runtime::vm) fn visit(cursor: &dyn Cursor, v: &mut dyn FrameRootVisitor) {
    v.visit_vm_capacity(1, size_of_val(cursor));
    cursor.visit_capacity(v);
}

// Both LibraryCall and the definition-miss reconstruction route own an
// operand base. An adjacent value must never be mistaken for a reply.
pub(super) fn cursor_answer(
    values: &mut Vec<Expr>,
    base: usize,
    waiting: bool,
) -> std::result::Result<Option<Expr>, EvalError> {
    if values.len().checked_sub(base) != Some(usize::from(waiting)) {
        return Err(error("invalid library cursor result slot"));
    }
    Ok(if waiting { values.pop() } else { None })
}

#[derive(rum_derive::FrameRootTrace)]
enum Phase {
    Start(Symbol, SharedArgs),
    Cursor(Box<dyn Cursor>, bool),
    Tail,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct LibraryCall {
    base: usize,
    phase: Phase,
    #[cfg(test)]
    pub(in crate::runtime::vm) origin: Symbol,
}

impl LibraryCall {
    pub(in crate::runtime::vm) fn new(name: Symbol, args: SharedArgs, base: usize) -> Self {
        Self {
            base,
            phase: Phase::Start(name, args),
            #[cfg(test)]
            origin: name,
        }
    }

    pub(in crate::runtime::vm) fn advance(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
    ) -> std::result::Result<Step, EvalError> {
        let waiting = matches!(self.phase, Phase::Cursor(_, true) | Phase::Tail);
        let answer = cursor_answer(values, self.base, waiting)?;
        let next = match std::mem::replace(&mut self.phase, Phase::Tail) {
            Phase::Start(name, args) => {
                let start = driver(s, name).ok_or_else(|| error("missing stdlib cursor driver"))?;
                #[cfg(test)]
                s.vm_issue_event(name, super::super::oracle::Event::DriverCallback)?;
                start(s, name, args)?
            }
            Phase::Cursor(c, _) => {
                #[cfg(test)]
                s.vm_issue_event(self.origin, super::super::oracle::Event::DriverCallback)?;
                c.advance(s, answer)?
            }
            Phase::Tail => {
                return answer
                    .map(Step::Return)
                    .ok_or_else(|| error("missing library cursor return"));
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

    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        if let Phase::Cursor(c, _) = &self.phase {
            visit(c.as_ref(), v);
        }
    }
}
