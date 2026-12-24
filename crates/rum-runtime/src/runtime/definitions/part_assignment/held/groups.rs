//! A group selects a List of values. Validate every branch before guest work,
//! then copy each touched container once, even for All or repeated indices.
use super::*;
use crate::runtime::native_stack_guard::NativeStackDepth;
use plan::Entry;
use rebuild::{Spines, Write};

struct Branch<'a> {
    head: &'a SharedExpr,
    args: &'a SharedArgs,
    entries: Option<Vec<Entry<'a>>>,
    slots: Vec<usize>,
    group: bool,
    children: Option<usize>,
    update: Option<&'a Expr>,
}

impl<'a> Branch<'a> {
    fn value(&self, i: usize) -> (&'a Expr, bool) {
        let slot = self.slots[i];
        if let Some(entries) = &self.entries {
            let entry = entries[slot];
            (entry.value, entry.delayed)
        } else {
            (&self.args[slot], false)
        }
    }

    fn replacement(&self, i: usize) -> Option<&'a Expr> {
        let value = self.update?;
        if self.group {
            if let Expr::Call { head, args } = value {
                if is_system_symbol_name(head, "List") && args.len() == self.slots.len() {
                    return Some(&args[i]);
                }
            }
        }
        Some(value)
    }
}

// Breadth first keeps each set of children contiguous. All links are indices
// into the following level. Neither traversal uses the native call stack.
fn branches<'a>(
    budget: &mut Budget<'_>,
    root: &'a Expr,
    steps: &'a [Expr],
    mut depth: NativeStackDepth<'_>,
    update: Option<&'a Expr>,
) -> Result<Vec<Branch<'a>>, Failure> {
    let mut pending = Vec::new();
    budget.push(&mut pending, (root, update))?;
    let mut nodes = Vec::new();
    for (level, selector) in steps.iter().enumerate() {
        budget.poll()?;
        let last = level + 1 == steps.len();
        for index in nodes.len()..pending.len() {
            let (current, update) = pending[index];
            let Expr::Call { head, args } = current else {
                return Err(Failure::Depth(root.clone()));
            };
            let entries = if is_system_symbol_name(head, "Association") {
                Some(Entry::entries(budget, args)?.ok_or(Failure::Owner)?)
            } else if is_system_symbol_name(head, "List") {
                None
            } else {
                return Err(Failure::Invalid(format!(
                    "expected a List or Association at this level of the Part path, got {current}"
                )));
            };
            let slots = selectors::slots(budget, current, args, entries.as_deref(), selector)?;
            let node = Branch {
                head,
                args,
                entries,
                slots,
                group: selectors::grouped(selector),
                children: (!last).then_some(pending.len()),
                update,
            };
            if !last {
                for i in 0..node.slots.len() {
                    if i % POLL_STRIDE == 0 {
                        budget.poll()?;
                    }
                    let (child, delayed) = node.value(i);
                    if delayed
                        && matches!(child, Expr::Call {head,..} if is_system_symbol_name(head, "List"))
                    {
                        return Err(Failure::Invalid(
                            "cannot descend through a delayed List value in a Part assignment"
                                .into(),
                        ));
                    }
                    budget.push(&mut pending, (child, node.replacement(i)))?;
                }
            }
            budget.push(&mut nodes, node)?;
        }
        if !last {
            depth = depth.child().ok_or_else(|| Failure::Depth(root.clone()))?;
        }
    }
    Ok(nodes)
}

fn outputs(budget: &mut Budget<'_>, count: usize) -> Result<Vec<Option<Expr>>, EvalError> {
    let mut values = Vec::new();
    budget.reserve(&mut values, count)?;
    values.resize_with(count, || None);
    Ok(values)
}

pub(super) fn select(
    budget: &mut Budget<'_>,
    root: &Expr,
    steps: &[Expr],
    depth: NativeStackDepth<'_>,
) -> Result<(Expr, bool), Failure> {
    let nodes = branches(budget, root, steps, depth, None)?;
    let mut values = outputs(budget, nodes.len())?;
    let mut delayed = false;
    let mut list = None;
    for (index, node) in nodes.iter().enumerate().rev() {
        if index % POLL_STRIDE == 0 {
            budget.poll()?;
        }
        let mut child = |budget: &mut Budget<'_>, i: usize| -> Result<Expr, Failure> {
            if let Some(start) = node.children {
                return values[start + i].take().ok_or(Failure::Owner);
            }
            let (value, late) = node.value(i);
            delayed |= late;
            Ok(budget.copy(value)?)
        };
        values[index] = Some(if node.group {
            if list.is_none() {
                budget.head()?;
            }
            let head = list.get_or_insert_with(|| SharedExpr::new(system_expr("List")));
            let mut items = budget.arguments(node.slots.len())?;
            for i in 0..node.slots.len() {
                if i % POLL_STRIDE == 0 {
                    budget.poll()?;
                }
                items.push(child(budget, i)?);
            }
            Expr::call_shared(head.clone(), SharedArgs::new(items))
        } else {
            child(budget, 0)?
        });
    }
    Ok((
        values.into_iter().next().flatten().ok_or(Failure::Owner)?,
        delayed,
    ))
}

pub(super) fn rebuild(
    budget: &mut Budget<'_>,
    root: &Expr,
    steps: &[Expr],
    depth: NativeStackDepth<'_>,
    update: &Expr,
) -> Result<Option<Write>, Failure> {
    let nodes = branches(budget, root, steps, depth, Some(update))?;
    let mut spines = Spines::for_steps(budget, nodes.len())?;
    let mut values = outputs(budget, nodes.len())?;
    let mut rule = None;
    for (index, node) in nodes.iter().enumerate().rev() {
        let mut output = None;
        for (i, &slot) in node.slots.iter().enumerate() {
            if i % POLL_STRIDE == 0 {
                budget.poll()?;
            }
            let value = match node.children {
                Some(start) => values[start + i].as_ref(),
                None => node.replacement(i),
            };
            // Empty groups have no writes, including to a delayed ancestor.
            let Some(value) = value else { continue };
            let items = match &mut output {
                None => output.insert(node.copy_items(budget)?),
                Some(items) => items,
            };
            let mut value = budget.copy(value)?;
            if let Some(entries) = &node.entries {
                if rule.is_none() {
                    budget.head()?;
                }
                let head = rule.get_or_insert_with(|| SharedExpr::new(system_expr("Rule")));
                let mut pair = budget.arguments(2)?;
                pair.push(budget.copy(entries[slot].key)?);
                pair.push(value);
                value = Expr::call_shared(head.clone(), SharedArgs::new(pair));
            }
            items[slot] = value;
        }
        if let Some(items) = output {
            let args = SharedArgs::new(items);
            spines.keep(node.args, &args);
            values[index] = Some(Expr::call_shared(node.head.clone(), args));
        }
    }
    Ok(values
        .into_iter()
        .next()
        .flatten()
        .map(|value| Write { value, spines }))
}

impl Branch<'_> {
    fn copy_items(&self, budget: &mut Budget<'_>) -> Result<Vec<Expr>, EvalError> {
        let len = self.entries.as_ref().map_or(self.args.len(), Vec::len);
        let mut items = budget.arguments(len)?;
        for i in 0..len {
            if i % POLL_STRIDE == 0 {
                budget.poll()?;
            }
            let item = match &self.entries {
                Some(entries) => entries[i].rule,
                None => &self.args[i],
            };
            items.push(budget.copy(item)?);
        }
        Ok(items)
    }
}
