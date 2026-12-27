use super::{Budget, Compiler, Expr, MatcherArg, Phase, Result, Stack, Work, blank, sequence};
use super::{Pattern, pattern};
use crate::runtime::{
    CompiledOptionalDefault as DefaultValue, CompiledOptionalPattern, strip_hold_pattern,
};

pub(super) fn slots<const VERSION: u16>(
    budget: &Budget<VERSION>,
    n: usize,
) -> Result<Vec<MatcherArg>> {
    super::slots(budget, n, || MatcherArg::Single(blank()))
}

impl Compiler {
    pub(super) fn argument<'a, const VERSION: u16>(
        &mut self,
        head: &'a Expr,
        expr: &'a Expr,
        mut slot: &'a mut MatcherArg,
        position: &mut usize,
        pending: &mut Stack<'_, Work<'a>, VERSION>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        let mut expr = strip_hold_pattern(expr);
        let shape = pattern(expr);
        if let Some(Pattern::Sequence(items) | Pattern::Orderless(items)) = shape {
            let children = slots(budget, items.len())?;
            *slot = if matches!(shape, Some(Pattern::Sequence(_))) {
                MatcherArg::PatternSequenceGroup(children)
            } else {
                MatcherArg::OrderlessPatternSequenceGroup(children)
            };
            if let MatcherArg::PatternSequenceGroup(args)
            | MatcherArg::OrderlessPatternSequenceGroup(args) = slot
            {
                pending.push(Work::Args(head, items, args))?;
            }
            return Ok(());
        }

        let mut first = true;
        while let Some(Pattern::Optional(child, default)) = pattern(expr) {
            budget.poll(Phase::Matcher)?;
            let default = match default {
                Some(value) => DefaultValue::Explicit(budget.copy_expr(value)?),
                None if first => DefaultValue::Implicit {
                    head: budget.copy_expr(head)?,
                    position: *position,
                },
                None => DefaultValue::UnavailableImplicit,
            };
            first = false;
            *slot = MatcherArg::Optional(CompiledOptionalPattern {
                inner: budget.rebuilt_box(MatcherArg::Single(blank()))?,
                default,
            });
            let MatcherArg::Optional(optional) = slot else {
                return Err("missing optional pattern");
            };
            slot = &mut optional.inner;
            expr = strip_hold_pattern(child);
        }
        *position += 1;
        if let Some(spec) = sequence::shape(expr) {
            let (sequence, child) = spec.build(expr, budget, &mut self.options)?;
            *slot = MatcherArg::Sequence(sequence);
            if let (Some(inner), MatcherArg::Sequence(pattern)) = (child, slot) {
                pending.push(Work::Node(inner, &mut pattern.matcher))?;
            }
        } else {
            *slot = MatcherArg::Single(blank());
            if let MatcherArg::Single(inner) = slot {
                pending.push(Work::Node(expr, inner))?;
            }
        }
        Ok(())
    }
}
