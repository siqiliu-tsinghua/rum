//! Predicate-only walks for groundness, RHS splicing and shallow dispatch.
//! The general sequence and association helpers build owned matchers and
//! canonical rule expressions. These probes must stay on borrowed values.

use super::{Budget, Expr, Phase, Result, sequence};
use crate::runtime::{
    is_system_symbol_name, pattern_alternatives, pattern_blank_head, pattern_condition,
    pattern_except, pattern_named_pattern, pattern_optional, pattern_orderless_sequence_items,
    pattern_sequence_items, pattern_test, pattern_verbatim_inner, sequence_items,
};

pub(super) fn pair(item: &Expr) -> Option<(&Expr, &Expr, bool)> {
    let Expr::Call { head, args } = item else {
        return None;
    };
    let [key, value] = args.as_slice() else {
        return None;
    };
    let delayed = is_system_symbol_name(head, "RuleDelayed");
    (delayed || is_system_symbol_name(head, "Rule")).then_some((key, value, delayed))
}

pub(super) fn entries<'a>(
    expr: &'a Expr,
    budget: &Budget,
    phase: Phase,
) -> Result<Option<&'a [Expr]>> {
    let Expr::Call { head, args } = expr else {
        return Ok(None);
    };
    let [spec] = args.as_slice() else {
        return Ok(None);
    };
    if !is_system_symbol_name(head, "KeyValuePattern") {
        return Ok(None);
    }
    if pair(spec).is_some() {
        return Ok(Some(std::slice::from_ref(spec)));
    }
    let Expr::Call { head, args } = spec else {
        return Ok(None);
    };
    if !is_system_symbol_name(head, "List") {
        return Ok(None);
    }
    for item in args {
        budget.poll(phase)?;
        if pair(item).is_none() {
            return Ok(None);
        }
    }
    Ok(Some(args))
}

impl Budget {
    pub(in crate::runtime) fn variable_arity(&self, expr: &Expr) -> bool {
        sequence::shape(expr).is_some()
            || pattern_sequence_items(expr).is_some()
            || pattern_orderless_sequence_items(expr).is_some()
            || pattern_optional(expr).is_some()
    }

    pub(in crate::runtime) fn pattern_syntax(&self, expr: &Expr) -> Result<bool> {
        self.scan(expr, Phase::Index, false)
    }

    pub(in crate::runtime::session::binary_snapshot) fn ground(&self, lhs: &Expr) -> Result<bool> {
        Ok(!self.scan(
            crate::runtime::strip_hold_pattern(lhs),
            Phase::Inspect,
            false,
        )?)
    }

    pub(in crate::runtime::session::binary_snapshot) fn may_splice(
        &self,
        rhs: &Expr,
    ) -> Result<bool> {
        self.scan(rhs, Phase::Inspect, true)
    }

    fn scan(&self, mut expr: &Expr, phase: Phase, splicing: bool) -> Result<bool> {
        let mut pending = self.stack();
        loop {
            self.poll(phase)?;
            if let Expr::Call { head, args } = expr {
                if !splicing
                    && (pattern_verbatim_inner(expr).is_some()
                        || pattern_named_pattern(expr).is_some()
                        || pattern_condition(expr).is_some()
                        || pattern_test(expr).is_some()
                        || pattern_except(expr).is_some()
                        || pattern_alternatives(expr).is_some()
                        || entries(expr, self, phase)?.is_some()
                        || pattern_blank_head(expr).is_some()
                        || self.variable_arity(expr))
                {
                    return Ok(true);
                }
                if !args.is_empty() {
                    pending.push(args.as_slice())?;
                }
                expr = head;
            } else if let Some((arg, rest)) = pending.pop().and_then(|args| args.split_first()) {
                if splicing && sequence_items(arg).is_some() {
                    return Ok(true);
                }
                if !rest.is_empty() {
                    pending.push(rest)?;
                }
                expr = arg;
            } else {
                return Ok(false);
            }
        }
    }
}
