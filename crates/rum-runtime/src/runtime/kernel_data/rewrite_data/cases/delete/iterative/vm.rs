//! VM adapter for the same post-order deletion and parent rebuild steps.
use super::*;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct VmDelete {
    state: DeleteCasesTraversalState,
    pending: Option<(Expr, usize, usize, usize)>,
}

pub(in crate::runtime) enum DeleteStep {
    Match(Expr, Expr),
    Complete(Expr),
}

impl VmDelete {
    pub(in crate::runtime) fn new(
        expr: Expr,
        pattern: Expr,
        traversal: CasesTraversalConfig,
    ) -> Self {
        Self {
            state: DeleteCasesTraversalState {
                work: vec![DeleteCasesTraversalWork::Visit {
                    expr,
                    level: 0,
                    deleted_before: 0,
                }],
                pattern,
                traversal,
            },
            pending: None,
        }
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(
            self.state.work.capacity(),
            size_of::<DeleteCasesTraversalWork>(),
        );
        for work in &self.state.work {
            match work {
                DeleteCasesTraversalWork::FinishCall {
                    children,
                    rebuilt_args,
                    ..
                } => {
                    v.visit_vm_capacity(children.capacity(), size_of::<(bool, Expr, bool)>());
                    v.visit_vm_capacity(rebuilt_args.capacity(), size_of::<Expr>());
                }
                DeleteCasesTraversalWork::FinishAssociation {
                    children,
                    rebuilt_entries,
                    ..
                } => {
                    v.visit_vm_capacity(
                        children.capacity(),
                        size_of::<(bool, Option<Expr>, Expr, bool)>(),
                    );
                    v.visit_vm_capacity(rebuilt_entries.capacity(), size_of::<Expr>());
                }
                _ => (),
            }
        }
    }

    pub(in crate::runtime) fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub(in crate::runtime) fn pattern(&self) -> &Expr {
        &self.state.pattern
    }

    pub(in crate::runtime) fn step(
        &mut self,
        s: &mut Session,
        matched: bool,
    ) -> Result<DeleteStep, EvalError> {
        let completed = self.pending.take().map(|(expr, depth, start, before)| {
            let count = usize::from(matched);
            DeleteCasesOutcome {
                result: if matched {
                    DeleteCasesResult::Delete
                } else {
                    DeleteCasesResult::Keep(expr)
                },
                depth,
                deleted_count: before - start + count,
                exhausted: self.state.traversal.limit_reached(before + count),
            }
        });
        self.step_inner(s, completed, None)
    }

    /// Run a prepared atomic blank synchronously inside the traversal loop.
    /// Every leaf whose blank yields a verdict avoids the pending expression
    /// and pattern clones of the general Match protocol.
    pub(in crate::runtime) fn step_blank(
        &mut self,
        s: &mut Session,
        mut matches: impl FnMut(&Expr) -> Option<bool>,
    ) -> Result<DeleteStep, EvalError> {
        debug_assert!(self.pending.is_none());
        if s.current_time_deadline.is_none() && s.current_memory_limit.is_none() {
            if let Some(expr) = self.unchanged_flat_call(&mut matches) {
                return Ok(DeleteStep::Complete(expr));
            }
        }
        let fast: &mut dyn FnMut(&Expr) -> Option<bool> = &mut matches;
        self.step_inner(s, None, Some(fast))
    }

    /// A flat call cannot be matched by an atomic blank at its head, so when
    /// no level-one child matches the traversal must return the call unchanged.
    fn unchanged_flat_call(
        &mut self,
        matches: &mut impl FnMut(&Expr) -> Option<bool>,
    ) -> Option<Expr> {
        if self.state.work.len() != 1 || self.state.traversal.include_heads {
            return None;
        }
        let DeleteCasesTraversalWork::Visit {
            expr,
            level,
            deleted_before,
        } = self.state.work.first()?
        else {
            return None;
        };
        if *level != 0 || *deleted_before != 0 {
            return None;
        }
        let Expr::Call { args, .. } = expr else {
            return None;
        };
        if self.state.traversal.levels.matches(1, 1) {
            for arg in args.iter() {
                if !matches!(arg, Expr::Atom(_)) || matches(arg) != Some(false) {
                    return None;
                }
            }
        } else if !args.iter().all(|arg| matches!(arg, Expr::Atom(_))) {
            return None;
        }
        let DeleteCasesTraversalWork::Visit { expr, .. } = self.state.work.pop()? else {
            return None;
        };
        Some(expr)
    }

    #[inline]
    fn leaf_step(
        &mut self,
        fast: &mut Option<&mut dyn FnMut(&Expr) -> Option<bool>>,
        completed: &mut Option<DeleteCasesOutcome>,
        expr: Expr,
        level: usize,
        depth: usize,
        subtree_start: usize,
        deleted_before: usize,
    ) -> Option<DeleteStep> {
        let exhausted = self.state.traversal.limit_reached(deleted_before);
        if !exhausted && self.state.traversal.levels.matches(level, depth) {
            if let Some(matcher) = fast.as_mut() {
                if let Some(verdict) = (**matcher)(&expr) {
                    let count = usize::from(verdict);
                    *completed = Some(DeleteCasesOutcome {
                        result: if verdict {
                            DeleteCasesResult::Delete
                        } else {
                            DeleteCasesResult::Keep(expr)
                        },
                        depth,
                        deleted_count: deleted_before - subtree_start + count,
                        exhausted: self.state.traversal.limit_reached(deleted_before + count),
                    });
                    return None;
                }
            }
            self.pending = Some((expr.clone(), depth, subtree_start, deleted_before));
            return Some(DeleteStep::Match(self.state.pattern.clone(), expr));
        }
        *completed = Some(DeleteCasesOutcome {
            result: DeleteCasesResult::Keep(expr),
            depth,
            deleted_count: deleted_before - subtree_start,
            exhausted,
        });
        None
    }

    fn step_inner(
        &mut self,
        s: &mut Session,
        mut completed: Option<DeleteCasesOutcome>,
        mut fast: Option<&mut dyn FnMut(&Expr) -> Option<bool>>,
    ) -> Result<DeleteStep, EvalError> {
        while let Some(task) = self.state.work.pop() {
            s.enforce_active_time_limit()?;
            match task {
                DeleteCasesTraversalWork::Visit {
                    expr,
                    level,
                    deleted_before,
                } => {
                    if matches!(expr, Expr::Atom(_)) {
                        if let Some(step) = self.leaf_step(
                            &mut fast,
                            &mut completed,
                            expr,
                            level,
                            1,
                            deleted_before,
                            deleted_before,
                        ) {
                            return Ok(step);
                        }
                    } else {
                        s.schedule_delete_cases_visit(&mut self.state, expr, level, deleted_before)
                    }
                }
                DeleteCasesTraversalWork::FinishNode {
                    expr,
                    level,
                    depth,
                    subtree_start,
                    deleted_before,
                } => {
                    if let Some(step) = self.leaf_step(
                        &mut fast,
                        &mut completed,
                        expr,
                        level,
                        depth,
                        subtree_start,
                        deleted_before,
                    ) {
                        return Ok(step);
                    }
                }
                DeleteCasesTraversalWork::FinishCall {
                    children,
                    child_index,
                    level,
                    subtree_start,
                    deleted_before,
                    rebuilt_args,
                    max_child_depth,
                    rebuilt_head,
                    head_deleted,
                } => {
                    let child = completed
                        .take()
                        .ok_or_else(|| EvalError::VmError("missing DeleteCases child".into()))?;
                    completed = s.finish_delete_cases_traversal_call_child(
                        &mut self.state,
                        children,
                        child_index,
                        level,
                        subtree_start,
                        deleted_before,
                        rebuilt_args,
                        max_child_depth,
                        rebuilt_head,
                        head_deleted,
                        child,
                    );
                }
                DeleteCasesTraversalWork::FinishAssociation {
                    children,
                    child_index,
                    level,
                    subtree_start,
                    deleted_before,
                    rebuilt_entries,
                    max_child_depth,
                    rebuilt_head,
                    head_deleted,
                } => {
                    let child = completed.take().ok_or_else(|| {
                        EvalError::VmError("missing DeleteCases association entry".into())
                    })?;
                    completed = s.finish_delete_cases_traversal_association_child(
                        &mut self.state,
                        children,
                        child_index,
                        level,
                        subtree_start,
                        deleted_before,
                        rebuilt_entries,
                        max_child_depth,
                        rebuilt_head,
                        head_deleted,
                        child,
                    );
                }
            }
        }
        let outcome =
            completed.ok_or_else(|| EvalError::VmError("missing DeleteCases root".into()))?;
        Ok(DeleteStep::Complete(match outcome.result {
            DeleteCasesResult::Keep(expr) => expr,
            DeleteCasesResult::Delete => Expr::call(system_expr("Sequence"), Vec::new()),
            DeleteCasesResult::Splice(items) => Expr::call(system_expr("Sequence"), items),
        }))
    }
}
