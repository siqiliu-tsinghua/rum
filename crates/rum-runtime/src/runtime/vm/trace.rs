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
        if let Some(depth) = session.vm_trace_depth() {
            session.push_evaluation_pass_trace_at(before, after, caller_depth(depth, before));
        } else {
            session.push_evaluation_pass_trace(before, after);
        }
    }
}

// Inline symbol reads have no source level of their own. A closing call
// sheds its cycle root before publishing the transition.
fn caller_depth(depth: usize, before: &Expr) -> usize {
    let tracked = matches!(before, Expr::Call { .. })
        && crate::runtime::should_track_evaluation_cycle(before);
    depth.saturating_sub(usize::from(tracked))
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
        // Only a proven mark may remove a physically retained root. The
        // VM can also hold callers outside that projection, including a
        // symbol whose guard or own value has suspended. Keep those levels
        // even when this instruction closes the last projected root.
        let nested = session
            .vm_trace_depth()
            .filter(|&d| d > session.evaluation_stack.len())
            .map(|d| caller_depth(d, before));
        match nested.or(caller) {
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

impl Session {
    fn vm_trace_depth(&self) -> Option<usize> {
        match &self.engine.mode {
            super::Mode::Vm(debug) => debug.trace_depth,
            super::Mode::Walker => None,
        }
    }

    pub(in crate::runtime) fn vm_rule_trace_depth(&self, physical: usize) -> usize {
        self.vm_trace_depth()
            .map_or(physical, |d| d.saturating_sub(2))
    }
}

impl super::machine::Machine {
    /// Count only the active, cycle-tracked sources. A wait publishes a
    /// prefix physically, while queued replies publish none. Start outside
    /// that projection so the child and its callers are counted once on both
    /// paths. This read-only view never advances a return or changes a limit.
    pub(super) fn trace_depth(&mut self, s: &Session) -> usize {
        use super::control::Held;
        use super::frames::Frame;
        let (first, mut depth) = self
            .frames
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, frame)| {
                let Frame::Code(code) = frame else {
                    return None;
                };
                code.trace_prefix.map(|depth| (i, depth))
            })
            .unwrap_or_else(|| (0, self.outer_prefix().min(s.evaluation_stack.len())));
        for index in first..self.frames.len() {
            let (before, after) = self.frames.split_at_mut(index + 1);
            let code = match before.last_mut() {
                Some(Frame::Code(code)) => code,
                Some(Frame::Scope(scope)) => {
                    if matches!(
                        scope.phase,
                        super::scope::Phase::OwnGuard(..) | super::scope::Phase::ScalarGuard(..)
                    ) {
                        depth += 1;
                    }
                    continue;
                }
                _ => continue,
            };
            code.trace_prefix = Some(depth);
            let block = &self.program.blocks[code.block];
            let child = after.first();
            // A waiting caller owns its issued operand until the child
            // answers. A fixed-point revisit replaces the previous pass.
            let waiting =
                child.is_some() && !matches!(child, Some(Frame::Code(next)) if next.passes > 1);
            let completion =
                block
                    .completions
                    .get(code.next_completion)
                    .filter(|(start, end, _)| {
                        !waiting && *end == code.pc && *start <= code.last_pc && code.last_pc < *end
                    });
            let pc = if waiting { code.last_pc } else { code.pc };
            let own_read =
                completion.is_some_and(|(_, _, source)| matches!(source.expr, Expr::Atom(_)));
            // own_value_code ends its RHS with a symbol completion.
            // apply_after_head may append one more completion for a call.
            // The lookup owns the RHS but has returned before the argument
            // suffix. An own-value guard has the same owner in a Scope.
            let lookup = block
                .completions
                .iter()
                .rev()
                .take(2)
                .find_map(|(_, end, h)| expr_as_symbol(&h.expr).map(|_| *end));
            let in_body = lookup.is_none_or(|end| pc < end || pc == end && completion.is_some());
            if in_body && !own_read && lookup.is_some() {
                depth += 1;
            }
            let mut enter = |source: &Expr| {
                let expr = Held::instantiate_source(source, &block.parameters, &code.locals);
                depth += usize::from(crate::runtime::should_track_evaluation_cycle(&expr));
            };
            if in_body && !code.delegated && !own_read && (pc < block.len() || completion.is_some())
            {
                if let Some(root) = &block.root {
                    enter(root);
                }
            }
            for (start, end, source) in &block.sources {
                let live = match completion {
                    Some((first, last, _)) => !own_read && start <= first && last <= end,
                    None => *start <= pc && pc < *end,
                };
                if live {
                    enter(source);
                }
            }
        }
        depth
    }
}
