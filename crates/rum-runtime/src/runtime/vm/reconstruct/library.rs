//! Standard-library traversal state. Each transition owns its partial result
//! and requests at most one child evaluation on the VM operand stack.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session};
use rum_core::{Expr, SharedArgs, Symbol};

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
