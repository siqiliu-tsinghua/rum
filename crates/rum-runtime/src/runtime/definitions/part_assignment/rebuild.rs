//! Build a private spine. No reference to a mutable owner crosses a poll.
use super::*;
use plan::Plan;

// Keep one handle at each level of both spines until publication (or
// cancellation). Releasing parents first avoids recursive drop of a long
// uniquely owned path, including an incomplete rebuild on a budget error.
pub(super) struct Spines(Vec<(SharedArgs, SharedArgs)>);

impl Spines {
    #[inline]
    pub(super) fn for_steps(budget: &mut Budget<'_>, count: usize) -> Result<Self, EvalError> {
        let mut paths = Vec::new();
        if count > 1 {
            budget.reserve(&mut paths, count)?;
        }
        Ok(Self(paths))
    }

    #[inline]
    pub(super) fn keep(&mut self, old: &SharedArgs, new: &SharedArgs) {
        if self.0.capacity() != 0 {
            self.0.push((old.clone(), new.clone()));
        }
    }
}

impl Drop for Spines {
    fn drop(&mut self) {
        while self.0.pop().is_some() {}
    }
}

pub(super) struct Write {
    pub(super) value: Expr,
    pub(super) spines: Spines,
}

impl Plan<'_> {
    pub(super) fn apply(self, budget: &mut Budget<'_>, rhs: &Expr) -> Result<Write, EvalError> {
        let steps = self.0;
        let mut write = Write {
            value: budget.copy(rhs)?,
            spines: Spines::for_steps(budget, steps.len())?,
        };
        let mut rule_head = None;
        for (i, step) in steps.into_iter().rev().enumerate() {
            if i % POLL_STRIDE == 0 {
                budget.poll()?;
            }
            let mut child = write.value;
            let args = if let Some((entries, key)) = step.rules {
                if rule_head.is_none() {
                    budget.head()?;
                }
                let head = rule_head.get_or_insert_with(|| SharedExpr::new(system_expr("Rule")));
                let mut pair = budget.arguments(2)?;
                pair.push(budget.copy(key)?);
                pair.push(child);
                child = Expr::call_shared(head.clone(), SharedArgs::new(pair));
                Self::replace(
                    budget,
                    entries.iter().map(|entry| entry.rule),
                    step.slot,
                    child,
                )?
            } else {
                Self::replace(budget, step.args.iter(), step.slot, child)?
            };
            write.spines.keep(step.args, &args);
            write.value = Expr::call_shared(step.head.clone(), args);
        }
        Ok(write)
    }

    fn replace<'a>(
        budget: &mut Budget<'_>,
        mut values: impl ExactSizeIterator<Item = &'a Expr>,
        slot: usize,
        replacement: Expr,
    ) -> Result<SharedArgs, EvalError> {
        let mut updated = budget.arguments(values.len() + usize::from(slot == values.len()))?;
        for value in values.by_ref().take(slot) {
            Self::copy_sibling(budget, &mut updated, value)?;
        }
        updated.push(replacement);
        values.next();
        for value in values {
            Self::copy_sibling(budget, &mut updated, value)?;
        }
        Ok(SharedArgs::new(updated))
    }

    fn copy_sibling(
        budget: &mut Budget<'_>,
        values: &mut Vec<Expr>,
        value: &Expr,
    ) -> Result<(), EvalError> {
        if values.len() % POLL_STRIDE == POLL_STRIDE - 1 {
            budget.poll()?;
        }
        values.push(budget.copy(value)?);
        Ok(())
    }
}
