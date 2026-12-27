// A single pair of terms may have an arbitrarily wide common prefix.
// Follow compare_expr_canonical's lexicographic walk with explicit frames.
// Negative powers compare bases first, breaking ties by their exponents.
use super::{Budget, Expr, Phase, Result};
use crate::runtime::{
    Atom, compare_call_head_symbols, compare_expr_canonical, expr_as_symbol, power_args,
};
use num_traits::Signed;
use rum_core::IntValue;
use std::cmp::Ordering;

enum Next<'a> {
    Args(&'a [Expr], &'a [Expr]),
    Tie(Ordering),
}

#[inline]
pub(super) fn negative(power: Option<&[Expr; 2]>) -> Option<&Expr> {
    let [_, exponent] = power?;
    let is_negative = match exponent {
        Expr::Atom(Atom::Integer(IntValue::Small(value))) => *value < 0,
        Expr::Atom(Atom::Integer(IntValue::Big(value))) => value.is_negative(),
        Expr::Atom(Atom::Rational(value)) => value.numerator().is_negative(),
        _ => false,
    };
    is_negative.then_some(exponent)
}

// Canonical rational order compares two cross products. Bound these
// intermediates too, even if both input atoms fit the target separately.
#[inline]
fn width(expr: &Expr) -> Option<(usize, usize)> {
    match expr {
        Expr::Atom(Atom::Integer(IntValue::Small(n))) => {
            Some(((64 - n.unsigned_abs().leading_zeros()) as usize, 1))
        }
        Expr::Atom(Atom::Integer(IntValue::Big(n))) => Some((n.bits() as usize, 1)),
        Expr::Atom(Atom::Rational(r)) => Some((
            r.numerator().bits() as usize,
            r.denominator().bits() as usize,
        )),
        _ => None,
    }
}

fn leaf<const VERSION: u16>(lhs: &Expr, rhs: &Expr, budget: &Budget<VERSION>) -> Result<Ordering> {
    if let (Some((a, b)), Some((c, d))) = (width(lhs), width(rhs)) {
        if b > 1 || d > 1 {
            for (n, denominator) in [(a, d), (c, b)] {
                if n > 1 && denominator > 1 {
                    budget.integer(n + denominator)?;
                }
            }
        }
        let words = [a, b, c, d].into_iter().map(|n| n.div_ceil(64)).sum();
        return budget.number(words, || Ok(compare_expr_canonical(lhs, rhs)));
    }
    Ok(compare_expr_canonical(lhs, rhs))
}

pub(super) fn compare<'a, const VERSION: u16>(
    mut lhs: &'a Expr,
    mut rhs: &'a Expr,
    budget: &Budget<VERSION>,
) -> Result<Ordering> {
    let mut stack = budget.stack();
    loop {
        budget.poll(Phase::Compare)?;
        let left = power_args(lhs);
        let right = power_args(rhs);
        let tie = match (negative(left), negative(right)) {
            (Some(a), Some(b)) => Some(leaf(a, b, budget)?),
            (Some(_), None) => Some(Ordering::Less),
            (None, Some(_)) => Some(Ordering::Greater),
            (None, None) => None,
        };
        if let Some(tie) = tie {
            stack.push(Next::Tie(tie))?;
            if let Some([base, _]) = left {
                lhs = base;
            }
            if let Some([base, _]) = right {
                rhs = base;
            }
            continue;
        }
        let order = match (lhs, rhs) {
            (Expr::Call { head: a, args: xs }, Expr::Call { head: b, args: ys }) => {
                stack.push(Next::Args(xs, ys))?;
                if let (Some(a), Some(b)) = (expr_as_symbol(a), expr_as_symbol(b)) {
                    compare_call_head_symbols(a, b)
                } else {
                    lhs = a;
                    rhs = b;
                    continue;
                }
            }
            // Calls follow every atom. Avoid building a temporary rational
            // for a non-negative Power just to compare these ranks.
            (Expr::Call { .. }, _) => Ordering::Greater,
            (_, Expr::Call { .. }) => Ordering::Less,
            _ => leaf(lhs, rhs, budget)?,
        };
        if !order.is_eq() {
            return Ok(order);
        }
        loop {
            let tie = match stack.pop() {
                None => return Ok(Ordering::Equal),
                Some(Next::Tie(order)) => order,
                Some(Next::Args(xs, ys)) => {
                    if let (Some((x, xs)), Some((y, ys))) = (xs.split_first(), ys.split_first()) {
                        stack.push(Next::Args(xs, ys))?;
                        lhs = x;
                        rhs = y;
                        break;
                    }
                    xs.len().cmp(&ys.len())
                }
            };
            if !tie.is_eq() {
                return Ok(tie);
            }
        }
    }
}

// Structural equality for a Flat call's possibly compound Function head.
// The general graph comparison may memoize arbitrary pairs of nodes.
pub(super) fn same_head<'a, const VERSION: u16>(
    mut lhs: &'a Expr,
    mut rhs: &'a Expr,
    budget: &Budget<VERSION>,
) -> Result<bool> {
    let mut stack = budget.stack();
    loop {
        budget.poll(Phase::Compare)?;
        match (lhs, rhs) {
            (Expr::Call { head: a, args: xs }, Expr::Call { head: b, args: ys })
                if xs.len() == ys.len() =>
            {
                if !xs.is_empty() {
                    stack.push((xs.as_slice(), ys.as_slice()))?;
                }
                lhs = a;
                rhs = b;
            }
            (Expr::Atom(a), Expr::Atom(b)) if a == b => {
                let Some((xs, ys)) = stack.pop() else {
                    return Ok(true);
                };
                lhs = &xs[0];
                rhs = &ys[0];
                if xs.len() > 1 {
                    stack.push((&xs[1..], &ys[1..]))?;
                }
            }
            _ => return Ok(false),
        }
    }
}
