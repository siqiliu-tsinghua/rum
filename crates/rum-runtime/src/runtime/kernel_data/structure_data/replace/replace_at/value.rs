//! Resolve the same logical step for a read and its successful write. No
//! guest evaluation takes place here, even for a stored RuleDelayed body.
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;

fn entry_rules(
    budget: &mut Budget<'_>,
    head: &Expr,
    args: &SharedArgs,
    component: isize,
) -> Result<Option<SharedArgs>, EvalError> {
    // A negative component is a normalized ordinal in a verified flat
    // owner. Otherwise an earlier write may even have *created* this owner.
    if component < 0 {
        Ok(Some(args.clone()))
    } else if is_system_symbol_name(head, "Association") {
        canonical_association_rules(budget, args)
    } else {
        Ok(None)
    }
}

fn missing() -> EvalError {
    EvalError::VmError("missing previously selected ReplaceAt part".into())
}

impl Session {
    pub(in crate::runtime) fn replace_at_part(
        &self,
        expr: &Expr,
        path: &[isize],
    ) -> Result<Option<Expr>, EvalError> {
        let mut budget = Budget::new(self);
        let mut part = budget.copy(expr)?;
        for (depth, &component) in path.iter().enumerate() {
            if depth % 256 == 255 {
                budget.poll()?;
            }
            if component == 0 {
                part = match &part {
                    Expr::Call { head, .. } => budget.copy(head)?,
                    Expr::Atom(_) => structural_head_expr(&part),
                };
                continue;
            }
            let Expr::Call { head, args } = part else {
                return Ok(None);
            };
            let index = component.unsigned_abs() - 1;
            let rules = entry_rules(&mut budget, &head, &args, component)?;
            let Some(item) = rules.as_ref().unwrap_or(&args).get(index) else {
                return Ok(None);
            };
            let value = if rules.is_some() {
                flat_association_rule_parts(item).ok_or_else(missing)?.1
            } else {
                item
            };
            part = budget.copy(value)?;
        }
        Ok(Some(part))
    }

    pub(in crate::runtime) fn store_replace_at_part(
        &self,
        mut expr: Expr,
        path: &[isize],
        mut replacement: Expr,
    ) -> Result<Expr, EvalError> {
        let mut budget = Budget::new(self);
        let mut parents = Vec::new();
        if path.len() == 1 {
            // One step can rebuild at most the owner and its stored rule.
            budget.reserve(&mut parents, 2)?;
        }
        for (depth, &component) in path.iter().enumerate() {
            if depth % 256 == 255 {
                budget.poll()?;
            }
            if component == 0 {
                let args = match expr {
                    Expr::Call { head, args } => {
                        expr = budget.copy(&head)?;
                        args
                    }
                    Expr::Atom(_) => {
                        expr = structural_head_expr(&expr);
                        SharedArgs::new(budget.arguments(0)?)
                    }
                };
                budget.push(&mut parents, Parent { args, slot: None })?;
                continue;
            }
            let Expr::Call { head, args } = expr else {
                return Err(missing());
            };
            let index = component.unsigned_abs() - 1;
            let rules = entry_rules(&mut budget, &head, &args, component)?;
            let association = rules.is_some();
            expr = descend(
                &mut budget,
                &mut parents,
                head,
                rules.unwrap_or(args),
                index,
            )?;
            if association {
                // Keep the original key and rule head, including RuleDelayed.
                let Expr::Call { head, args } = expr else {
                    return Err(missing());
                };
                expr = descend(&mut budget, &mut parents, head, args, 1)?;
            }
        }
        for Parent { mut args, slot } in parents.into_iter().rev() {
            replacement = if let Some((head, index)) = slot {
                args.get_mut().ok_or_else(missing)?[index] = replacement;
                Expr::Call { head, args }
            } else {
                budget.head()?;
                Expr::call_with_shared_args(replacement, args)
            };
        }
        Ok(replacement)
    }
}

struct Parent {
    args: SharedArgs,
    // None denotes a head replacement. Argument edits reuse the head.
    slot: Option<(SharedExpr, usize)>,
}

// Keep unique spines private across successive edits. Detach an aliased
// vector explicitly so the budget sees its slots and any copied atom data.
fn descend(
    budget: &mut Budget<'_>,
    parents: &mut Vec<Parent>,
    head: SharedExpr,
    mut args: SharedArgs,
    index: usize,
) -> Result<Expr, EvalError> {
    if args.get_mut().is_none() {
        let mut detached = budget.arguments(args.len())?;
        for (i, item) in args.iter().enumerate() {
            if i % 256 == 255 {
                budget.poll()?;
            }
            detached.push(budget.copy(item)?);
        }
        args = SharedArgs::new(detached);
    }
    let slot = args
        .get_mut()
        .ok_or_else(missing)?
        .get_mut(index)
        .ok_or_else(missing)?;
    let child = std::mem::replace(slot, Expr::small_integer(0));
    budget.push(
        parents,
        Parent {
            args,
            slot: Some((head, index)),
        },
    )?;
    Ok(child)
}
