//! VM adapter for the same post-order deletion and parent rebuild steps.
use super::*;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct VmDelete {
    state: DeleteCasesTraversalState,
    pending: Option<(Expr, usize, usize, usize)>,
}

pub(in crate::runtime) enum DeleteStep {
    Match(Expr, Expr, VmDelete),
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

    pub(in crate::runtime) fn step(
        mut self,
        s: &mut Session,
        matched: bool,
    ) -> Result<DeleteStep, EvalError> {
        let mut completed = self.pending.take().map(|(expr, depth, start, before)| {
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
        while let Some(task) = self.state.work.pop() {
            s.enforce_active_time_limit()?;
            match task {
                DeleteCasesTraversalWork::Visit {
                    expr,
                    level,
                    deleted_before,
                } => s.schedule_delete_cases_visit(&mut self.state, expr, level, deleted_before),
                DeleteCasesTraversalWork::FinishNode {
                    expr,
                    level,
                    depth,
                    subtree_start,
                    deleted_before,
                } => {
                    let exhausted = self.state.traversal.limit_reached(deleted_before);
                    if !exhausted && self.state.traversal.levels.matches(level, depth) {
                        self.pending = Some((expr.clone(), depth, subtree_start, deleted_before));
                        return Ok(DeleteStep::Match(self.state.pattern.clone(), expr, self));
                    }
                    completed = Some(DeleteCasesOutcome {
                        result: DeleteCasesResult::Keep(expr),
                        depth,
                        deleted_count: deleted_before - subtree_start,
                        exhausted,
                    });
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
