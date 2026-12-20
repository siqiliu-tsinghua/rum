//! Choice points retain the bindings from before an argument or alternative.
//! Each candidate runs on the existing match stack, including its suffix.
use super::attributed::Head;
use super::matching::Test;
use super::*;
use std::collections::VecDeque;

#[derive(Clone, FrameRootTrace)]
pub(super) enum Argument {
    // Consume one pattern per turn. The input stays shared until the next
    // branching argument needs a standalone suffix.
    Ordered(VecDeque<MatcherArg>, SharedArgs, usize),
    Attributed(super::attributed::Head, Vec<MatcherArg>, SharedArgs),
    Keys(
        Vec<(MatcherNode, MatcherNode, bool)>,
        Vec<AssociationEntryForm>,
    ),

    Retry(Branches, SymbolExprMap),
    Except(MatcherNode, Expr, SymbolExprMap),
    Optional(Head, CompiledOptionalPattern),
    DefaultValue(Head, Box<MatcherArg>, usize),
    DefaultGuards(Expr, Vec<(Expr, SharedArgs)>),
}

impl Reconstruction {
    pub(super) fn choices(&mut self, mut choices: Vec<Vec<Test>>) {
        choices.reverse();
        self.try_choice(Branches::Ready(choices), self.bindings.clone());
    }

    pub(super) fn try_choice(&mut self, mut choices: Branches, bindings: SymbolExprMap) {
        let Some(actions) = choices.pop() else {
            self.matched = false;
            return;
        };
        self.matched = true;
        self.bindings = bindings.clone();
        if !choices.is_empty() {
            self.save_choices(choices, bindings);
        }
        self.work.extend(actions.into_iter().rev().map(Work::Match));
    }

    pub(super) fn argument(&mut self, arg: Argument) {
        self.work.push(Work::Match(Test::Argument(Box::new(arg))));
    }

    pub(super) fn run_argument(
        &mut self,
        s: &Session,
        arg: Argument,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        match arg {
            Argument::Retry(choices, bindings) => {
                if !self.matched {
                    self.try_choice(choices, bindings);
                }
            }
            Argument::Except(inner, value, bindings) => {
                self.bindings = bindings;
                self.matched = !self.matched;
                if self.matched {
                    self.work.push(Work::Match(Test::Node(inner, value)));
                }
            }
            Argument::DefaultGuards(rhs, rest) => {
                if self.matched {
                    self.work.push(Work::Eval(rhs));
                } else {
                    self.next_default(rest);
                }
            }
            _ if !self.matched => (),
            Argument::Attributed(head, patterns, parts) => self.attributed(head, patterns, parts),
            Argument::Keys(mut entries, candidates) => {
                if entries.is_empty() {
                    return Ok(());
                }
                let (key, value, delayed) = entries.remove(0);
                let mut choices = Vec::new();
                for (i, pair) in candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.delayed == delayed)
                {
                    let mut rest = candidates.clone();
                    rest.remove(i);
                    choices.push(vec![
                        Test::Node(key.clone(), pair.key.clone()),
                        Test::Node(value.clone(), pair.value.clone()),
                        Test::Argument(Box::new(Argument::Keys(entries.clone(), rest))),
                    ]);
                }
                self.choices(choices);
            }
            Argument::Ordered(mut patterns, parts, start) => {
                let Some(first) = patterns.pop_front() else {
                    self.matched = start == parts.len();
                    return Ok(());
                };
                match first {
                    MatcherArg::Single(node) => {
                        if let Some(value) = parts.get(start).cloned() {
                            self.argument(Argument::Ordered(patterns, parts, start + 1));
                            self.work.push(Work::Match(Test::Node(node, value)));
                        } else {
                            self.matched = false;
                        }
                    }
                    MatcherArg::Optional(optional) => {
                        self.optional(
                            Head::default(),
                            optional,
                            patterns.into(),
                            suffix(parts, start),
                        );
                    }
                    MatcherArg::Sequence(spec) => {
                        let patterns = Vec::from(patterns);
                        let remaining = min_required_matcher_arg_count(&patterns);
                        let max = parts[start..]
                            .len()
                            .checked_sub(remaining)
                            .map(|n| n.min(spec.max_len.unwrap_or(n)));
                        let Some(max) = max.filter(|&n| n >= spec.min_len) else {
                            self.matched = false;
                            return Ok(());
                        };
                        let branches = Branches::lengths(spec, patterns, suffix(parts, start), max);
                        self.try_choice(branches, self.bindings.clone());
                    }
                    MatcherArg::PatternSequenceGroup(group)
                    | MatcherArg::OrderlessPatternSequenceGroup(group) => {
                        for arg in group.into_iter().rev() {
                            patterns.push_front(arg);
                        }
                        self.argument(Argument::Ordered(patterns, parts, start));
                    }
                }
            }
            Argument::Optional(head, optional) => self.omission(s, head, optional, values.len()),
            Argument::DefaultValue(head, inner, base) => {
                let default = matching::answer(values, base)?;
                self.default_value(head, *inner, default);
            }
        }
        Ok(())
    }
}

fn suffix(parts: SharedArgs, start: usize) -> SharedArgs {
    if start == 0 {
        parts
    } else {
        parts[start..].to_vec().into()
    }
}

pub(super) fn ordered(patterns: Vec<MatcherArg>, parts: SharedArgs) -> Test {
    Test::Argument(Box::new(Argument::Ordered(patterns.into(), parts, 0)))
}

pub(super) fn sequence_tests(spec: &CompiledSequencePattern, items: &[Expr]) -> Vec<Test> {
    let mut actions: Vec<_> = items
        .iter()
        .map(|v| match &spec.matcher {
            MatcherNode::Exact(_) | MatcherNode::Blank { .. } => {
                Test::Node(spec.matcher.clone(), v.clone())
            }
            _ => Test::Item(spec.matcher.clone(), v.clone()),
        })
        .collect();
    let capture = sequence_expr(items.to_vec());
    if let Some(name) = spec.name {
        actions.push(Test::Bind(name, capture.clone()));
    }
    for check in &spec.checks {
        match check {
            SequencePatternCheck::Condition(test) => actions.push(Test::Guard(test.clone())),
            SequencePatternCheck::PatternTest(test) => {
                actions.push(Test::Predicate(test.clone(), capture.clone()))
            }
        }
    }
    actions
}

#[cfg(test)]
mod tests;
