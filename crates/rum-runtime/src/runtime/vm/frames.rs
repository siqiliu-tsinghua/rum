use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session, is_system_symbol_name, system_expr};
use rum_core::{Atom, Expr, SharedArgs};

use super::bytecode::{Program, Traversal};
use super::error;
use super::trace::TraversalTrace;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Frame {
    Code(Code),
    Literal(Option<Expr>),
    Each(Each),
    Feedback(Box<super::feedback::Feedback>),
    Prepared(Box<super::prepared::Prepared>),
    NativeReturn(super::machine::native::NativeReturn),
    Scope(Box<super::scope::Scope>),
    Library(Box<super::reconstruct::library::LibraryCall>),
    Reconstruct(Box<super::reconstruct::Reconstruction>),
    GuardedScalar(super::machine::guarded_scalar::GuardedScalar),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Code {
    pub(super) block: usize,
    pub(super) pc: usize,
    pub(super) catch_return: bool,
    /// This hosted trip already entered before its body became unstable.
    #[cfg(test)]
    pub(super) entry_noted: bool,
    pub(super) last_pc: usize,
    pub(super) next_completion: usize,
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
            catch_return: false,
            #[cfg(test)]
            entry_noted: false,
            last_pc: 0,
            next_completion: 0,
            base,
            locals,
            trace_source,
        }
    }
}

#[derive(rum_derive::FrameRootTrace)]
enum Callback {
    Compiled,
    Traced(TraversalTrace),
    PreparedFold(Expr),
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
    callback: Callback,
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
            callback: trace.map_or(Callback::Compiled, Callback::Traced),
        }
    }

    pub(super) fn prepared_fold(
        block: usize,
        args: &[Expr],
        base: usize,
        captures: &[Expr],
    ) -> Option<(Self, Expr)> {
        let [
            function,
            seed,
            Expr::Call {
                head,
                args: elements,
            },
        ] = args
        else {
            return None;
        };
        if matches!(seed, Expr::Call { head, .. } if is_system_symbol_name(head, "Sequence"))
            || !is_system_symbol_name(head, "List")
            || !matches!(function, Expr::Call { head, .. } if is_system_symbol_name(head, "Function"))
        {
            return None;
        }
        let mut each = Self::new(
            Traversal::Fold,
            block,
            elements.clone(),
            base,
            captures.to_vec(),
            None,
        );
        each.callback = Callback::PreparedFold(function.clone());
        Some((each, seed.clone()))
    }

    pub(super) fn advance(
        &mut self,
        session: &mut Session,
        values: &mut Vec<Expr>,
        program: &mut Program,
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
            if let (Callback::Traced(trace), Some(value)) = (&mut self.callback, values.last()) {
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
            let arguments = &locals[self.captures.len()..];
            let source = match &mut self.callback {
                Callback::Traced(trace) => Some(trace.body(arguments)?),
                // Earlier callbacks can bind a symbol in a later argument.
                // Only immutable scalar arguments can skip guest preparation.
                Callback::PreparedFold(function)
                    if !arguments.iter().all(|arg| {
                        matches!(arg, Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                    }) =>
                {
                    let call = Expr::call(function.clone(), arguments.to_vec());
                    let code = program.temporary_code(session, call, values.len(), false, None)?;
                    #[cfg(test)]
                    if let Some(key) = program.blocks[self.body].body_listener {
                        let block = &mut program.blocks[code.block];
                        let apply = block
                            .iter()
                            .rposition(|i| {
                                matches!(
                                    i,
                                    super::bytecode::Instruction::Guest(super::guest::Op::Apply(_))
                                )
                            })
                            .ok_or_else(|| error("missing prepared callback application"))?;
                        block.callback_apply = Some((apply, key));
                    }
                    return Ok(Some(code));
                }
                _ => None,
            };
            return Ok(Some(Code::new(self.body, values.len(), locals, source)));
        }
        let value = match self.mode {
            Traversal::Map => Expr::call(system_expr("List"), values.split_off(self.base)),
            Traversal::Scan => system_expr("Null"),
            Traversal::Fold => values
                .pop()
                .ok_or_else(|| error("missing final fold accumulator"))?,
        };
        if let Callback::Traced(trace) = &self.callback {
            trace.finish(session, &value);
        }
        values.push(value);
        Ok(None)
    }
}
