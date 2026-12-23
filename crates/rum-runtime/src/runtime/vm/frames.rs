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
    Each(Box<Each>),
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
    /// Number of passes already begun for this block's root expression.
    /// Inline operands start their own count, not their caller's.
    pub(super) passes: usize,
    /// This root only executes the resolved stage of a caller's pass. The
    /// original call (not the intermediate reheaded syntax) owns completion.
    pub(super) delegated: bool,
    pub(super) base: usize,
    pub(super) locals: Vec<Expr>,
    pub(super) trace_source: Option<Box<Expr>>,
    /// Callers cannot advance until this block returns. Only a traced turn
    /// or a guard in a program with selectors computes either observation.
    pub(super) callers: CallerPrefix,
}

/// Share the existing trace prefix slot. Neither observation includes
/// this block's own PC, which can move on to a different operand.
#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(super) enum CallerPrefix {
    Unobserved,
    Clear,
    Selecting,
    Traced(usize),
    TracedClear(usize),
    TracedSelecting(usize),
}

impl CallerPrefix {
    pub(super) fn new(depth: Option<usize>, selector: Option<bool>) -> Self {
        match (depth, selector) {
            (None, None) => Self::Unobserved,
            (None, Some(false)) => Self::Clear,
            (None, Some(true)) => Self::Selecting,
            (Some(n), None) => Self::Traced(n),
            (Some(n), Some(false)) => Self::TracedClear(n),
            (Some(n), Some(true)) => Self::TracedSelecting(n),
        }
    }

    pub(super) fn depth(self) -> Option<usize> {
        match self {
            Self::Traced(n) | Self::TracedClear(n) | Self::TracedSelecting(n) => Some(n),
            _ => None,
        }
    }

    pub(super) fn selector(self) -> Option<bool> {
        match self {
            Self::Unobserved | Self::Traced(_) => None,
            Self::Clear | Self::TracedClear(_) => Some(false),
            Self::Selecting | Self::TracedSelecting(_) => Some(true),
        }
    }
}

impl Code {
    /// Compact instructions such as InputString and literal Print can
    /// deliver a stable answer without a FinishCall. At the budget edge a
    /// *change* still requires another pass. Sources are in increasing end
    /// order and skipped arms have no issued instruction in their range.
    #[cold]
    pub(super) fn check_compact_pass(
        &self,
        block: &super::bytecode::Block,
        values: &[Expr],
        limit: usize,
    ) -> Result<(), EvalError> {
        let Some(answer) = values.get(self.base..).and_then(|args| args.last()) else {
            return Ok(());
        };
        let changed = |expr| {
            super::control::Held::instantiate_source(expr, &block.parameters, &self.locals)
                != *answer
        };
        if limit <= 1 {
            let start = block.sources.partition_point(|(_, end, _)| *end < self.pc);
            for (first, end, source) in &block.sources[start..] {
                if *end != self.pc {
                    break;
                }
                if *first <= self.last_pc && self.last_pc < *end && changed(source) {
                    return Err(EvalError::EvaluationPassLimitExceeded { limit });
                }
            }
        }
        if self.pc == block.len() && !self.delegated && block.root.as_ref().is_some_and(changed) {
            return Err(EvalError::EvaluationPassLimitExceeded { limit });
        }
        Ok(())
    }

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
            passes: 1,
            delegated: false,
            base,
            locals,
            trace_source: trace_source.map(Box::new),
            callers: CallerPrefix::Unobserved,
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
    pub(super) elements: SharedArgs,
    next: usize,
    base: usize,
    pub(super) captures: Vec<Expr>,
    callback: Callback,
    /// A full application owns its own pass, including its trace event.
    applied: bool,
}

impl Each {
    /// Input element and output positions after the most recent advance.
    pub(super) fn positions(&self) -> (Traversal, usize, usize, bool) {
        (self.mode, self.base, self.next, self.applied)
    }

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
            applied: false,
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
        caller: Option<&Frame>,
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
            if self.applied {
                self.applied = false;
            } else if let (Callback::Traced(trace), Some(value)) =
                (&mut self.callback, values.last())
            {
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
            // As in Fold, an earlier callback may have rebound any non-
            // scalar. Recheck preparation (also wrappers and upvalues) for
            // this element only. Keep the caller and prefix in place.
            let application = match &self.callback {
                _ if self.mode == Traversal::Map
                    && !crate::runtime::expr_is_self_evaluating_atom(arg) =>
                {
                    let Some(Frame::Code(code)) = caller else {
                        return Err(error("missing Map application owner"));
                    };
                    Some(code.map_function(&program.blocks[code.block])?)
                }
                // Earlier callbacks can bind a symbol in a later argument.
                // Only immutable scalar arguments can skip guest preparation.
                Callback::PreparedFold(function)
                    if !arguments.iter().all(|arg| {
                        matches!(arg, Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                    }) =>
                {
                    Some(function.clone())
                }
                _ => None,
            };
            if let Some(function) = application {
                self.applied = true;
                let call = Expr::call(function, arguments.to_vec());
                let code = program.temporary_code(session, call, values.len(), false, None)?;
                #[cfg(test)]
                if let Some(key) = program.blocks[self.body].body_listener {
                    let block = &mut program.blocks[code.block];
                    let apply = block
                        .iter()
                        .rposition(|i| {
                            matches!(
                                i,
                                super::bytecode::Instruction::Guest(
                                    super::guest::Op::PrepareArguments(..)
                                )
                            )
                        })
                        .ok_or_else(|| error("missing prepared callback application"))?;
                    block.callback_apply = Some((apply, key));
                }
                return Ok(Some(code));
            }
            let source = match &mut self.callback {
                Callback::Traced(trace) => Some(trace.body(arguments)?),
                _ => None,
            };
            // This block is the body of an applied Function. Catch its
            // Return at the same boundary as a full application, leaving
            // the traversal ready for the next element.
            let mut code = Code::new(self.body, values.len(), locals, source);
            code.catch_return = true;
            return Ok(Some(code));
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
