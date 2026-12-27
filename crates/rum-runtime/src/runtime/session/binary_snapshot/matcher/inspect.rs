//! Predicate-only walks for groundness, RHS splicing and shallow dispatch.
//! The general sequence and association helpers build owned matchers and
//! canonical rule expressions. These probes must stay on borrowed values.

use super::{Budget, Expr, Phase, Result, sequence};
use super::{Pattern, pattern};
use crate::runtime::is_system_symbol_name;

#[inline]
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

pub(super) fn entries<'a, const VERSION: u16>(
    expr: &'a Expr,
    budget: &Budget<VERSION>,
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

impl<const VERSION: u16> Budget<VERSION> {
    pub(in crate::runtime) fn variable_arity(&self, expr: &Expr) -> bool {
        sequence::shape(expr).is_some()
            || matches!(
                pattern(expr),
                Some(Pattern::Sequence(_) | Pattern::Orderless(_) | Pattern::Optional(..))
            )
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
                    && (pattern(expr).is_some()
                        || entries(expr, self, phase)?.is_some()
                        || sequence::shape(expr).is_some())
                {
                    return Ok(true);
                }
                if !args.is_empty() {
                    pending.push(args.as_slice())?;
                }
                expr = head;
            } else if let Some((arg, rest)) = pending.pop().and_then(|args| args.split_first()) {
                if splicing
                    && matches!(arg, Expr::Call { head, .. } if is_system_symbol_name(head, "Sequence"))
                {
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
