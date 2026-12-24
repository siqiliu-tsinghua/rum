//! Apply a logical plan without evaluating the tree or any delayed body.
//! Remember the original kind of each parent even when position 0 changes.
use super::plan::insert_replace_plan_target;
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;

struct Rebuild<'a> {
    budget: Budget<'a>,
    rule_head: Option<SharedExpr>,
}

impl<'a> Rebuild<'a> {
    fn new(session: &'a Session) -> Self {
        Self {
            budget: Budget::new(session),
            rule_head: None,
        }
    }
}

type Children = BTreeMap<isize, ReplacePlanNode>;

struct Parent {
    head: SharedExpr,
    args: SharedArgs,
    association: bool,
    updated: Vec<Expr>,
    children: Children,
    component: isize,
}

impl Parent {
    fn planned(budget: &mut Budget<'_>, expr: Expr, children: Children) -> Result<Self, EvalError> {
        let edits_args = children
            .last_key_value()
            .is_some_and(|(&component, _)| component > 0);
        let mut parent = Self::new(budget, expr, edits_args)?;
        parent.children = children;
        Ok(parent)
    }

    fn new(budget: &mut Budget<'_>, expr: Expr, edits_args: bool) -> Result<Self, EvalError> {
        let (head, args) = match expr {
            Expr::Call { head, args } => (head, args),
            Expr::Atom(_) => {
                budget.head()?;
                (
                    SharedExpr::new(structural_head_expr(&expr)),
                    SharedArgs::new(Vec::new()),
                )
            }
        };

        let rules = if edits_args && is_system_symbol_name(&head, "Association") {
            canonical_association_rules(budget, &args)?
        } else {
            None
        };
        let association = rules.is_some();
        let args = rules.unwrap_or(args);
        let updated = if edits_args {
            budget.arguments(args.len())?
        } else {
            Vec::new()
        };
        Ok(Self {
            head,
            args,
            association,
            updated,
            children: BTreeMap::new(),
            component: 0,
        })
    }

    fn copy_until(&mut self, budget: &mut Budget<'_>, end: usize) -> Result<(), EvalError> {
        for item in &self.args[self.updated.len()..end] {
            if self.updated.len() % 256 == 255 {
                budget.poll()?;
            }
            self.updated.push(budget.copy(item)?);
        }
        Ok(())
    }

    fn store(&mut self, rebuild: &mut Rebuild<'_>, value: Expr) -> Result<(), EvalError> {
        if self.component == 0 {
            rebuild.budget.head()?;
            self.head = SharedExpr::new(value);
        } else if self.association {
            let rule = &self.args[self.updated.len()];
            let Some((key, _)) = flat_association_rule_parts(rule) else {
                return Err(EvalError::VmError(
                    "missing ReplacePart association rule".into(),
                ));
            };
            if rebuild.rule_head.is_none() {
                rebuild.budget.head()?;
            }
            let head = rebuild
                .rule_head
                .get_or_insert_with(|| SharedExpr::new(system_expr("Rule")));
            let mut pair = rebuild.budget.arguments(2)?;
            pair.push(rebuild.budget.copy(key)?);
            pair.push(value);
            self.updated
                .push(Expr::call_shared(head.clone(), SharedArgs::new(pair)));
        } else {
            self.updated.push(value);
        }
        Ok(())
    }

    fn position(&mut self, budget: &mut Budget<'_>, component: isize) -> Result<bool, EvalError> {
        self.component = component;
        if component == 0 {
            return Ok(true);
        }
        let index = component as usize - 1;
        if index >= self.args.len() {
            return Ok(false);
        }
        self.copy_until(budget, index)?;
        if index % 256 == 255 {
            budget.poll()?;
        }
        Ok(true)
    }

    fn original(&self) -> Result<&Expr, EvalError> {
        if self.component == 0 {
            return Ok(&self.head);
        }
        let item = &self.args[self.component as usize - 1];
        if !self.association {
            return Ok(item);
        }
        flat_association_rule_parts(item)
            .map(|(_, value)| value)
            .ok_or_else(|| EvalError::VmError("missing ReplacePart association value".into()))
    }

    fn next(&mut self, rebuild: &mut Rebuild<'_>) -> Result<Option<(Expr, Children)>, EvalError> {
        while let Some((component, plan)) = self.children.pop_first() {
            if !self.position(&mut rebuild.budget, component)? {
                continue;
            }
            let value = match plan.action {
                Some(ReplacePlanAction::Immediate(rhs)) => rhs,
                None => rebuild.budget.copy(self.original()?)?,
            };
            if !plan.children.is_empty() {
                return Ok(Some((value, plan.children)));
            }
            self.store(rebuild, value)?;
        }
        Ok(None)
    }

    fn finish(mut self, budget: &mut Budget<'_>) -> Result<Expr, EvalError> {
        let args = if self.updated.is_empty() {
            self.args
        } else {
            self.copy_until(budget, self.args.len())?;
            SharedArgs::new(self.updated)
        };
        Ok(Expr::call_shared(self.head, args))
    }
}

impl Session {
    pub(super) fn apply_guarded_replace_part_targets(
        &mut self,
        expr: Expr,
        mut targets: Vec<GuardedReplacePartTarget>,
        rules: &[ReplacePartRule],
    ) -> Result<Expr, EvalError> {
        targets.retain(|t| t.state == GuardedReplacePartTargetState::Accepted);
        let Some(last) = targets.last() else {
            return Ok(expr);
        };
        let value = |t: &GuardedReplacePartTarget| {
            substitute_rule_bindings(&rules[t.rule_index].rhs, &t.bindings)
        };
        // A strictly increasing stream of direct edits already has plan order.
        // Prefix conflicts, repeats and reverse spans still need the tree.
        if targets.iter().all(|t| t.path.len() == 1)
            && targets.windows(2).all(|w| w[0].path[0] < w[1].path[0])
        {
            let mut rebuild = Rebuild::new(self);
            let mut parent = Parent::new(&mut rebuild.budget, expr, last.path[0] > 0)?;
            for t in &targets {
                if parent.position(&mut rebuild.budget, t.path[0])? {
                    parent.store(&mut rebuild, value(t))?;
                }
            }
            return parent.finish(&mut rebuild.budget);
        }
        let mut plan = ReplacePlanNode::default();
        for t in &targets {
            insert_replace_plan_target(&mut plan, &t.path, ReplacePlanAction::Immediate(value(t)));
        }
        self.apply_replace_plan_owned(expr, plan)
    }

    pub(super) fn apply_replace_plan_owned(
        &mut self,
        expr: Expr,
        plan: ReplacePlanNode,
    ) -> Result<Expr, EvalError> {
        let expr = match plan.action {
            Some(ReplacePlanAction::Immediate(rhs)) => rhs,
            None => expr,
        };
        if plan.children.is_empty() {
            return Ok(expr);
        }

        let mut rebuild = Rebuild::new(self);
        let mut parents = Vec::new();
        let mut current = Parent::planned(&mut rebuild.budget, expr, plan.children)?;
        loop {
            if let Some((value, children)) = current.next(&mut rebuild)? {
                rebuild.budget.push(&mut parents, current)?;
                current = Parent::planned(&mut rebuild.budget, value, children)?;
                continue;
            }
            let value = current.finish(&mut rebuild.budget)?;
            let Some(mut parent) = parents.pop() else {
                return Ok(value);
            };
            parent.store(&mut rebuild, value)?;
            current = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iterative_replace_plan_rebuild_preserves_unchanged_sibling_storage() {
        const DEPTH: usize = 16;
        let unchanged = Expr::call(system_expr("unchanged"), vec![Expr::small_integer(2)]);
        let unchanged_before = unchanged.clone();
        let mut expr = Expr::call(system_expr("List"), vec![Expr::small_integer(1), unchanged]);
        let mut plan = ReplacePlanNode::default();
        plan.children.insert(
            1,
            ReplacePlanNode {
                action: Some(ReplacePlanAction::Immediate(Expr::small_integer(9))),
                children: BTreeMap::new(),
            },
        );
        for _ in 0..DEPTH {
            expr = Expr::call(system_expr("List"), vec![expr]);
            let mut parent_plan = ReplacePlanNode::default();
            parent_plan.children.insert(1, plan);
            plan = parent_plan;
        }

        let replaced = Session::new()
            .apply_replace_plan_owned(expr, plan)
            .expect("immediate ReplacePart plan should complete");
        let mut cursor = &replaced;
        for _ in 0..DEPTH {
            let Expr::Call { args, .. } = cursor else {
                panic!("rebuilt wrapper should remain a call")
            };
            cursor = &args[0];
        }
        let Expr::Call { args, .. } = cursor else {
            panic!("iteratively rebuilt expression should remain a call")
        };
        assert_eq!(args[0], Expr::small_integer(9));
        let Expr::Call {
            head: before_head,
            args: before_args,
        } = &unchanged_before
        else {
            panic!("unchanged fixture should be a call")
        };
        let Expr::Call {
            head: after_head,
            args: after_args,
        } = &args[1]
        else {
            panic!("unchanged sibling should remain a call")
        };

        assert!(SharedExpr::ptr_eq(before_head, after_head));
        assert!(SharedArgs::ptr_eq(before_args, after_args));
    }
}
