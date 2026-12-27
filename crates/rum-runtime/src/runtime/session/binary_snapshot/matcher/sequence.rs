//! Decompose a sequence without compiling the inner rule just to ask if
//! it is a sequence. Nested checks are stored from inside to outside.

use super::super::{Budget, Phase, Result, symbols};
use super::{Pattern, pattern};
use crate::runtime::{
    Atom, CompiledSequencePattern, Expr, MatcherArg, MatcherNode, MatcherPatternHead as Head,
    SYSTEM_CONTEXT, SequenceGreediness, SequencePatternCheck, Symbol, expr_as_non_negative_usize,
    expr_as_symbol, is_system_symbol_name, matcher_pattern_head, strip_hold_pattern,
};

// The explicit bound is an integer, a singleton, or a closed or
// unbounded pair. A malformed spec is an ordinary call.
#[inline]
fn bounds(spec: &Expr) -> Option<(usize, Option<usize>)> {
    let parts = match spec {
        Expr::Call { head, args } if is_system_symbol_name(head, "List") => args.as_slice(),
        _ => std::slice::from_ref(spec),
    };
    match parts {
        [one] => {
            let count = expr_as_non_negative_usize(one)?;
            Some((count, Some(count)))
        }
        [min, max] => {
            let min = expr_as_non_negative_usize(min)?;
            if is_system_symbol_name(max, "Infinity") {
                return Some((min, None));
            }
            let max = expr_as_non_negative_usize(max)?;
            (min <= max).then_some((min, Some(max)))
        }
        _ => None,
    }
}

enum Base<'a> {
    Blank(Option<&'a Expr>),
    Repeated(&'a Expr),
    Options,
}

pub(super) struct Sequence<'a> {
    base: Base<'a>,
    bounds: (usize, Option<usize>),
    name: Option<Symbol>,
    greediness: SequenceGreediness,
    checks: usize,
}

// The normal OptionsPattern predicate recursively unwraps these two
// constructs, including malformed Optional wrappers with extra arguments.
#[inline]
fn options(mut expr: &Expr) -> bool {
    loop {
        let Expr::Call { head, args } = strip_hold_pattern(expr) else {
            return false;
        };
        match (matcher_pattern_head(head), args.as_slice()) {
            (Some(Head::Pattern), [_, inner]) | (Some(Head::Optional), [inner, ..]) => expr = inner,
            (Some(Head::OptionsPattern), [] | [_]) => return true,
            _ => return false,
        }
    }
}

// All wrapper chains are bounded by MAX_DEPTH. Calling the ordinary
// decompose_sequence_pattern here would recursively allocate a matcher.
#[inline]
pub(super) fn shape(mut expr: &Expr) -> Option<Sequence<'_>> {
    let mut name = None;
    let mut greediness = None;
    let mut checks = 0;
    let (base, bounds) = loop {
        expr = strip_hold_pattern(expr);
        let Expr::Call { head, args } = expr else {
            return None;
        };
        let system = matcher_pattern_head(head)?;
        match (system, args.as_slice()) {
            (Head::Pattern, [id, inner]) => {
                if name.is_some() {
                    return None;
                }
                name = Some(*expr_as_symbol(id)?);
                expr = inner;
            }
            (Head::Condition | Head::PatternTest, [inner, _]) => {
                checks += 1;
                expr = inner;
            }
            (Head::Longest | Head::Shortest, [inner]) => {
                greediness.get_or_insert(if system == Head::Longest {
                    SequenceGreediness::Longest
                } else {
                    SequenceGreediness::Shortest
                });
                expr = inner;
            }
            (Head::BlankSequence | Head::BlankNullSequence, [] | [_]) => {
                break (
                    Base::Blank(args.first()),
                    (usize::from(system == Head::BlankSequence), None),
                );
            }
            (Head::Repeated | Head::RepeatedNull, [inner] | [inner, _]) => {
                let bounds = match args.get(1) {
                    Some(spec) => bounds(spec)?,
                    None => (usize::from(system == Head::Repeated), None),
                };
                break (Base::Repeated(inner), bounds);
            }
            _ if options(expr) => break (Base::Options, (0, None)),
            _ => return None,
        }
    };
    Some(Sequence {
        name,
        checks,
        bounds,
        base,
        greediness: greediness.unwrap_or(SequenceGreediness::Shortest),
    })
}

impl<'a> Sequence<'a> {
    pub(super) fn build<const VERSION: u16>(
        self,
        mut expr: &Expr,
        budget: &Budget<VERSION>,
        options: &mut Option<[Symbol; 2]>,
    ) -> Result<(CompiledSequencePattern, Option<&'a Expr>)> {
        let mut checks = budget.rebuilt_vec(self.checks)?;
        while checks.len() < self.checks {
            budget.poll(Phase::Matcher)?;
            expr = strip_hold_pattern(expr);
            if let Some(Pattern::Test(inner, test)) = pattern(expr) {
                checks.push(SequencePatternCheck::PatternTest(budget.copy_expr(test)?));
                expr = inner;
            } else if let Some(Pattern::Condition(inner, condition)) = pattern(expr) {
                checks.push(SequencePatternCheck::Condition(
                    budget.copy_expr(condition)?,
                ));
                expr = inner;
            } else if let Expr::Call { head, args } = expr {
                let index = usize::from(Head::Pattern.matches(head));
                expr = args.get(index).ok_or("missing sequence wrapper")?;
            } else {
                return Err("missing sequence check");
            }
        }
        checks.reverse();
        let (matcher, inner) = match self.base {
            Base::Blank(head) => (
                MatcherNode::Blank {
                    head_constraint: head.map(|h| budget.copy_expr(h)).transpose()?,
                },
                None,
            ),
            Base::Repeated(inner) => (super::blank(), Some(inner)),
            Base::Options => (option_rules(options, budget)?, None),
        };
        Ok((
            CompiledSequencePattern {
                min_len: self.bounds.0,
                max_len: self.bounds.1,
                matcher,
                name: self.name,
                checks,
                greediness: self.greediness,
            },
            inner,
        ))
    }
}

fn option_rules<const VERSION: u16>(
    options: &mut Option<[Symbol; 2]>,
    budget: &Budget<VERSION>,
) -> Result<MatcherNode> {
    if options.is_none() {
        let heads = [
            (SYSTEM_CONTEXT, "Rule", 0),
            (SYSTEM_CONTEXT, "RuleDelayed", 0),
        ];
        let names = symbols::intern(&heads, budget)?;
        *options = Some(names.try_into().map_err(|_| "missing option rule heads")?);
    }
    let mut nodes = budget.rebuilt_vec(2)?;
    for &head in options.as_ref().ok_or("missing option rule heads")? {
        let mut args = budget.rebuilt_vec(2)?;
        args.push(MatcherArg::Single(super::blank()));
        args.push(MatcherArg::Single(super::blank()));
        nodes.push(MatcherNode::Call {
            head: budget.rebuilt_box(MatcherNode::Exact(Expr::Atom(Atom::Symbol(head))))?,
            args,
        });
    }
    Ok(MatcherNode::Alternatives(nodes))
}
