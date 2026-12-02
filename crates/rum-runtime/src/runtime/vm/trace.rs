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

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct TraversalTrace {
    function: Expr,
    before_finish: Expr,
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
        let [function, _] = args.as_ref() else {
            return Err(error("invalid traversal trace arity"));
        };
        let before_finish = match mode {
            Traversal::Scan => source.clone(),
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
        })
    }

    pub fn body(&self, arg: &Expr) -> Result<Expr, EvalError> {
        match call_items_with_head(&self.function, &system_expr("Function")) {
            Some([body]) => Ok(substitute_slots(body, std::slice::from_ref(arg))),
            Some([param, body]) => {
                let name =
                    expr_as_symbol(param).ok_or_else(|| error("invalid traced parameter"))?;
                let mut bindings = SymbolExprMap::default();
                bindings.insert(*name, arg.clone());
                Ok(substitute_lexical_bindings(
                    body,
                    &bindings,
                    &BTreeSet::new(),
                ))
            }
            _ => Err(error("invalid traced callback")),
        }
    }

    pub fn returned(&self, session: &mut Session, arg: &Expr, result: &Expr) {
        pass(
            session,
            &Expr::call(self.function.clone(), vec![arg.clone()]),
            result,
        );
    }

    pub fn finish(&self, session: &mut Session, result: &Expr) {
        pass(session, &self.before_finish, result);
    }
}
