//! Walker-visible evaluation passes for compiled expressions and traversal
//! callbacks. The concrete source carries the same fresh binder identities
//! through every pass of a call, including across input waits.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    EvalError, Session, SymbolExprMap, call_items_with_head, expr_as_symbol,
    substitute_lexical_bindings, substitute_slots, system_expr,
};
use rum_core::{Expr, SharedArgs};
use std::collections::BTreeSet;

use super::bytecode::Traversal;
use super::error;

pub(super) fn at_path<'a>(mut source: &'a Expr, path: &[usize]) -> Result<&'a Expr, EvalError> {
    for &i in path {
        let Expr::Call { args, .. } = source else {
            return Err(error("invalid trace path"));
        };
        source = args.get(i).ok_or_else(|| error("invalid trace path"))?;
    }
    Ok(source)
}

pub(super) fn pass(session: &mut Session, before: &Expr, after: &Expr) {
    if before != after {
        session.push_evaluation_pass_trace(before, after);
    }
}

/// A passing instruction can close a level that a wait kept live, so the
/// session's stack is one longer than the caller's. `caller` is that level's
/// caller prefix, proven by the instruction's own mark and root; the pass
/// then belongs to the caller's depth, as it does without a wait.
pub(super) fn pass_at_depth(
    session: &mut Session,
    before: &Expr,
    after: &Expr,
    caller: Option<usize>,
) {
    if before != after {
        match caller {
            Some(depth) => session.push_evaluation_pass_trace_at(before, after, depth),
            None => session.push_evaluation_pass_trace(before, after),
        }
    }
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct TraversalTrace {
    function: Expr,
    before_finish: Expr,
    pending_call: Option<Expr>,
}

impl TraversalTrace {
    pub fn start(
        session: &mut Session,
        mode: Traversal,
        source: &Expr,
        elements: &SharedArgs,
    ) -> Result<Self, EvalError> {
        let Expr::Call { args, .. } = source else {
            return Err(error("invalid traversal trace source"));
        };
        let Some(function) = args.first() else {
            return Err(error("invalid traversal trace arity"));
        };
        let before_finish = match mode {
            Traversal::Scan | Traversal::Fold => source.clone(),
            Traversal::Map => {
                let calls = elements
                    .iter()
                    .map(|arg| Expr::call(function.clone(), vec![arg.clone()]))
                    .collect();
                let mapped = Expr::call(system_expr("List"), calls);
                pass(session, source, &mapped);
                mapped
            }
        };
        Ok(Self {
            function: function.clone(),
            before_finish,
            pending_call: None,
        })
    }

    pub fn body(&mut self, args: &[Expr]) -> Result<Expr, EvalError> {
        self.pending_call = Some(Expr::call(self.function.clone(), args.to_vec()));
        match call_items_with_head(&self.function, &system_expr("Function")) {
            Some([body]) => Ok(substitute_slots(body, args)),
            Some([param, body]) => {
                let params = call_items_with_head(param, &system_expr("List"))
                    .unwrap_or_else(|| std::slice::from_ref(param));
                let mut bindings = SymbolExprMap::default();
                for (param, arg) in params.iter().zip(args) {
                    let name =
                        expr_as_symbol(param).ok_or_else(|| error("invalid traced parameter"))?;
                    bindings.insert(*name, arg.clone());
                }
                Ok(substitute_lexical_bindings(
                    body,
                    &bindings,
                    &BTreeSet::new(),
                ))
            }
            _ => Err(error("invalid traced callback")),
        }
    }

    pub fn returned(&mut self, session: &mut Session, result: &Expr) -> Result<(), EvalError> {
        let call = self
            .pending_call
            .take()
            .ok_or_else(|| error("missing callback trace source"))?;
        pass(session, &call, result);
        Ok(())
    }

    pub fn finish(&self, session: &mut Session, result: &Expr) {
        pass(session, &self.before_finish, result);
    }
}
