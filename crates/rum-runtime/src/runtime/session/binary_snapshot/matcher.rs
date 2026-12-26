//! Cold, iterative matcher construction. Fill final slots in place, keeping
//! just the unvisited siblings on the work stack. The evaluator's compiler
//! has no clock checks and can clone a large implicit head per argument.

use super::budget::{Budget, Phase, Stack};
use super::{Expr, Result, Symbol};
use crate::runtime::{
    DefinitionConditionMatcher, MatcherArg, MatcherNode, pattern_alternatives, pattern_blank_head,
    pattern_condition, pattern_except, pattern_named_pattern, pattern_optional, pattern_test,
    pattern_verbatim_inner, strip_hold_pattern,
};

mod arguments;
mod inspect;
mod sequence;

pub(super) fn blank() -> MatcherNode {
    MatcherNode::Blank {
        head_constraint: None,
    }
}

type Pair = (MatcherNode, MatcherNode, bool);

enum Work<'a> {
    Node(&'a Expr, &'a mut MatcherNode),
    Alternatives(&'a [Expr], &'a mut [MatcherNode]),
    Pairs(&'a [Expr], &'a mut [Pair]),
    Args(&'a Expr, &'a [Expr], &'a mut [MatcherArg]),
    ResumePosition(usize),
}

#[derive(Default)]
pub(super) struct Compiler {
    options: Option<[Symbol; 2]>,
}

impl Compiler {
    pub(super) fn compile(
        &mut self,
        lhs: &Expr,
        normalized: &Expr,
        guards: &[Expr],
        budget: &Budget,
    ) -> Result<MatcherNode> {
        budget.cleanup.prepare(budget)?;
        let mut root = if guards.is_empty() {
            blank()
        } else {
            let mut copies = budget.rebuilt_vec(guards.len())?;
            for guard in guards {
                budget.poll(Phase::Matcher)?;
                copies.push(budget.copy_expr(guard)?);
            }
            MatcherNode::DefinitionCondition(budget.rebuilt_box(DefinitionConditionMatcher {
                inner: blank(),
                lhs: budget.copy_expr(lhs)?,
                guards: copies.into_boxed_slice(),
            })?)
        };
        let slot = match &mut root {
            MatcherNode::DefinitionCondition(rule) => &mut rule.inner,
            other => other,
        };
        if let Err(error) = self.fill(normalized, slot, budget) {
            budget.cleanup.matcher(&mut root);
            return Err(error);
        }
        Ok(root)
    }

    fn fill(&mut self, normalized: &Expr, result: &mut MatcherNode, budget: &Budget) -> Result<()> {
        let mut pending = budget.stack();
        let mut position = 1;
        pending.push(Work::Node(normalized, result))?;
        while let Some(task) = pending.pop() {
            budget.poll(Phase::Matcher)?;
            match task {
                Work::Node(expr, slot) => node(expr, slot, &mut position, &mut pending, budget)?,
                Work::Alternatives(items, slots) => {
                    if let Some((item, rest)) = items.split_first() {
                        let (first, others) =
                            slots.split_first_mut().ok_or("missing alternative")?;
                        pending.push(Work::Alternatives(rest, others))?;
                        pending.push(Work::Node(item, first))?;
                    }
                }
                Work::Pairs(items, slots) => {
                    if let Some((item, rest)) = items.split_first() {
                        let ((key, value, delayed), others) =
                            slots.split_first_mut().ok_or("missing entry")?;
                        let (k, v, d) = inspect::pair(item).ok_or("invalid key-value entry")?;
                        *delayed = d;
                        pending.push(Work::Pairs(rest, others))?;
                        pending.push(Work::Node(v, value))?;
                        pending.push(Work::Node(k, key))?;
                    }
                }
                Work::Args(head, items, slots) => {
                    if let Some((item, rest)) = items.split_first() {
                        let (first, others) =
                            slots.split_first_mut().ok_or("missing matcher argument")?;
                        pending.push(Work::Args(head, rest, others))?;
                        self.argument(head, item, first, &mut position, &mut pending, budget)?;
                    }
                }
                Work::ResumePosition(saved) => position = saved,
            }
        }
        Ok(())
    }
}

fn slots<T>(budget: &Budget, n: usize, init: impl Fn() -> T) -> Result<Vec<T>> {
    let mut slots = budget.rebuilt_vec(n)?;
    for _ in 0..n {
        budget.poll(Phase::Matcher)?;
        slots.push(init());
    }
    Ok(slots)
}

fn node<'a>(
    expr: &'a Expr,
    slot: &'a mut MatcherNode,
    position: &mut usize,
    pending: &mut Stack<'_, Work<'a>>,
    budget: &Budget,
) -> Result<()> {
    use MatcherNode::*;
    let mut expr = strip_hold_pattern(expr);
    while let Some((inner, _)) = pattern_optional(expr) {
        expr = strip_hold_pattern(inner);
    }
    if let Some(inner) = pattern_verbatim_inner(expr) {
        *slot = Exact(budget.copy_expr(inner)?);
    } else if let Some(items) = inspect::entries(expr, budget, Phase::Matcher)? {
        *slot = KeyValuePattern(slots(budget, items.len(), || (blank(), blank(), false))?);
        if let KeyValuePattern(entries) = slot {
            pending.push(Work::Pairs(items, entries))?;
        }
    } else if let Some((name, child)) = pattern_named_pattern(expr) {
        *slot = Named {
            name: *name,
            inner: budget.rebuilt_box(blank())?,
        };
        if let Named { inner, .. } = slot {
            pending.push(Work::Node(child, inner))?;
        }
    } else if let Some((child, test)) = pattern_condition(expr) {
        *slot = Condition {
            inner: budget.rebuilt_box(blank())?,
            condition: budget.copy_expr(test)?,
        };
        if let Condition { inner, .. } = slot {
            pending.push(Work::Node(child, inner))?;
        }
    } else if let Some((child, predicate)) = pattern_test(expr) {
        *slot = PatternTest {
            inner: budget.rebuilt_box(blank())?,
            test: budget.copy_expr(predicate)?,
        };
        if let PatternTest { inner, .. } = slot {
            pending.push(Work::Node(child, inner))?;
        }
    } else if let Some((excluded_expr, other)) = pattern_except(expr) {
        *slot = Except {
            excluded: budget.rebuilt_box(blank())?,
            inner: budget.rebuilt_box(blank())?,
        };
        if let Except { excluded, inner } = slot {
            if let Some(child) = other {
                pending.push(Work::Node(child, inner))?;
            }
            pending.push(Work::Node(excluded_expr, excluded))?;
        }
    } else if let Some(items) = pattern_alternatives(expr) {
        *slot = Alternatives(slots(budget, items.len(), blank)?);
        if let Alternatives(alternatives) = slot {
            pending.push(Work::Alternatives(items, alternatives))?;
        }
    } else if let Some(constraint) = pattern_blank_head(expr) {
        *slot = Blank {
            head_constraint: constraint.map(|h| budget.copy_expr(h)).transpose()?,
        };
    } else if let Expr::Call {
        head: h,
        args: items,
    } = expr
    {
        *slot = Call {
            head: budget.rebuilt_box(blank())?,
            args: arguments::slots(budget, items.len())?,
        };
        if let Call { head, args } = slot {
            pending.push(Work::ResumePosition(*position))?;
            *position = 1;
            pending.push(Work::Args(h, items, args))?;
            pending.push(Work::Node(h, head))?;
        }
    } else {
        *slot = Exact(budget.copy_expr(expr)?);
    }
    Ok(())
}
