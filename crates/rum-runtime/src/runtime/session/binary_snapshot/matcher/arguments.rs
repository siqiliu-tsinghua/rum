use super::{Budget, Compiler, Expr, MatcherArg, Phase, Result, Stack, Work, blank, sequence};
use crate::runtime::{
    CompiledOptionalDefault as DefaultValue, CompiledOptionalPattern, pattern_optional,
    pattern_orderless_sequence_items, pattern_sequence_items, strip_hold_pattern,
};

pub(super) fn slots(budget: &Budget, n: usize) -> Result<Vec<MatcherArg>> {
    super::slots(budget, n, || MatcherArg::Single(blank()))
}

impl Compiler {
    pub(super) fn argument<'a>(
        &mut self,
        head: &'a Expr,
        expr: &'a Expr,
        mut slot: &'a mut MatcherArg,
        position: &mut usize,
        pending: &mut Stack<'_, Work<'a>>,
        budget: &Budget,
    ) -> Result<()> {
        let mut expr = strip_hold_pattern(expr);
        let sequence = pattern_sequence_items(expr);
        if let Some(items) = sequence.or_else(|| pattern_orderless_sequence_items(expr)) {
            let children = slots(budget, items.len())?;
            *slot = if sequence.is_some() {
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
        while let Some((child, default)) = pattern_optional(expr) {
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
            let MatcherArg::Optional(pattern) = slot else {
                return Err("missing optional pattern");
            };
            slot = &mut pattern.inner;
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
