use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session, system_expr};
use rum_core::{Expr, SharedArgs};

use super::bytecode::Traversal;
use super::error;
use super::trace::TraversalTrace;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Frame {
    Code(Code),
    Each(Each),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Code {
    pub(super) block: usize,
    pub(super) pc: usize,
    pub(super) base: usize,
    pub(super) locals: Vec<Expr>,
    pub(super) trace_source: Option<Expr>,
}

impl Code {
    pub(super) fn new(
        block: usize,
        base: usize,
        locals: Vec<Expr>,
        trace_source: Option<Expr>,
    ) -> Self {
        Self {
            block,
            pc: 0,
            base,
            locals,
            trace_source,
        }
    }
}

/// The completed Map prefix occupies the value stack at base. Scan discards
/// one result between callbacks. Captures belong to this invocation.
#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Each {
    mode: Traversal,
    body: usize,
    elements: SharedArgs,
    next: usize,
    base: usize,
    pub(super) captures: Vec<Expr>,
    trace: Option<TraversalTrace>,
}

impl Each {
    pub(super) fn new(
        mode: Traversal,
        body: usize,
        elements: SharedArgs,
        base: usize,
        captures: Vec<Expr>,
        trace: Option<TraversalTrace>,
    ) -> Self {
        Self {
            mode,
            body,
            elements,
            next: 0,
            base,
            captures,
            trace,
        }
    }

    pub(super) fn advance(
        &mut self,
        session: &mut Session,
        values: &mut Vec<Expr>,
    ) -> Result<Option<Code>, EvalError> {
        let results = match self.mode {
            Traversal::Map => self.next,
            Traversal::Fold => 1,
            Traversal::Scan => usize::from(self.next > 0),
        };
        if values.len().checked_sub(self.base) != Some(results) {
            return Err(error(
                "callback result count disagrees with traversal cursor",
            ));
        }
        if self.next > 0 {
            if let (Some(trace), Some(value)) = (&mut self.trace, values.last()) {
                trace.returned(session, value)?;
            }
            if self.mode == Traversal::Scan {
                values.pop();
            }
        }
        if let Some(arg) = self.elements.get(self.next) {
            self.next += 1;
            let mut locals = self.captures.clone();
            if self.mode == Traversal::Fold {
                locals.push(
                    values
                        .pop()
                        .ok_or_else(|| error("missing fold accumulator"))?,
                );
            }
            locals.push(arg.clone());
            let source = self
                .trace
                .as_mut()
                .map(|trace| trace.body(&locals[self.captures.len()..]))
                .transpose()?;
            return Ok(Some(Code::new(self.body, values.len(), locals, source)));
        }
        let value = match self.mode {
            Traversal::Map => Expr::call(system_expr("List"), values.split_off(self.base)),
            Traversal::Scan => system_expr("Null"),
            Traversal::Fold => values
                .pop()
                .ok_or_else(|| error("missing final fold accumulator"))?,
        };
        if let Some(trace) = &self.trace {
            trace.finish(session, &value);
        }
        values.push(value);
        Ok(None)
    }
}
