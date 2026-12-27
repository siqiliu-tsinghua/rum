//! Borrowed view for the iterative compiler and its two predicate walks.
//! Decode the registered head and arguments once. No normal matcher,
//! owned expression or process-wide dispatch cache is needed here.

use super::{Expr, Symbol};
use crate::runtime::{MatcherPatternHead as Head, expr_as_symbol, matcher_pattern_head};

pub(in crate::runtime) enum Pattern<'a> {
    Verbatim(&'a Expr),
    Named(&'a Symbol, &'a Expr),
    Condition(&'a Expr, &'a Expr),
    Test(&'a Expr, &'a Expr),
    Except(&'a Expr, Option<&'a Expr>),
    Optional(&'a Expr, Option<&'a Expr>),
    Alternatives(&'a [Expr]),
    Sequence(&'a [Expr]),
    Orderless(&'a [Expr]),
    Blank(Option<&'a Expr>),
}

#[inline]
pub(in crate::runtime) fn pattern(expr: &Expr) -> Option<Pattern<'_>> {
    let Expr::Call { head, args } = expr else {
        return None;
    };
    Some(match (matcher_pattern_head(head)?, args.as_slice()) {
        (Head::Verbatim, [inner]) => Pattern::Verbatim(inner),
        (Head::Pattern, [name, inner]) => Pattern::Named(expr_as_symbol(name)?, inner),
        (Head::Condition, [inner, cond]) => Pattern::Condition(inner, cond),
        (Head::PatternTest, [inner, test]) => Pattern::Test(inner, test),
        (Head::Except, [excluded, rest @ ..]) if rest.len() <= 1 => {
            Pattern::Except(excluded, rest.first())
        }
        (Head::Optional, [inner, rest @ ..]) if rest.len() <= 1 => {
            Pattern::Optional(inner, rest.first())
        }
        (Head::Alternatives, items) => Pattern::Alternatives(items),
        (Head::PatternSequence, items) => Pattern::Sequence(items),
        (Head::OrderlessPatternSequence, items) => Pattern::Orderless(items),
        (Head::Blank | Head::BlankSequence | Head::BlankNullSequence, [] | [_]) => {
            Pattern::Blank(args.first())
        }
        _ => return None,
    })
}
