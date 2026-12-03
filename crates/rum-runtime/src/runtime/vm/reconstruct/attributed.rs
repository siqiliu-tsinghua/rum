//! Flat and Orderless calls consume candidate partitions in the matcher order.
use super::arguments::Argument;
use super::matching::Test;
use super::*;

#[derive(Clone, FrameRootTrace)]
pub(super) struct Head {
    pub flat: Option<Expr>,
    pub orderless: bool,
    pub one_identity: bool,
}

impl Head {
    fn rest(&self, patterns: Vec<MatcherArg>, parts: SharedArgs) -> Test {
        Test::Argument(Box::new(Argument::Attributed(
            self.clone(),
            patterns,
            parts,
        )))
    }

    fn partitions(
        &self,
        arg: &MatcherArg,
        rest: &[MatcherArg],
        values: &[Expr],
    ) -> Vec<(SharedArgs, SharedArgs)> {
        if self.orderless {
            return Session::vm_orderless_choices(
                arg,
                rest,
                values,
                self.flat.as_ref(),
                self.one_identity,
            );
        }
        let Some(mut max) = values
            .len()
            .checked_sub(min_required_matcher_arg_count(rest))
        else {
            return Vec::new();
        };
        let (min, reverse) = match arg {
            MatcherArg::Sequence(spec) => {
                max = max.min(spec.max_len.unwrap_or(max));
                (spec.min_len, spec.greediness == SequenceGreediness::Longest)
            }
            _ => (1, false),
        };
        let mut pairs = Vec::new();
        for len in min..=max {
            let group = values[..len].to_vec();
            let rest: SharedArgs = values[len..].to_vec().into();
            pairs.push((group.into(), rest.clone()));
            if len == 1 && !self.one_identity && matches!(arg, MatcherArg::Single(_)) {
                if let Some(head) = &self.flat {
                    pairs.push((
                        vec![Expr::call(head.clone(), vec![values[0].clone()])].into(),
                        rest,
                    ));
                }
            }
        }
        if reverse {
            pairs.reverse();
        }
        pairs
    }
}

impl Reconstruction {
    pub(super) fn attributed(
        &mut self,
        head: Head,
        mut patterns: Vec<MatcherArg>,
        values: SharedArgs,
    ) -> Result<(), EvalError> {
        if patterns.is_empty() {
            self.matched = values.is_empty();
            return Ok(());
        }
        let first = patterns.remove(0);
        let (arg, default) = match first {
            MatcherArg::Optional(optional) => (*optional.inner, Some(optional.default)),
            arg => (arg, None),
        };
        let mut choices = Vec::new();
        for (selected, rest) in head.partitions(&arg, &patterns, &values) {
            let mut actions = match &arg {
                MatcherArg::Single(node) => {
                    let selected = match selected.as_ref() {
                        [one] => one.clone(),
                        _ => {
                            let Some(flat) = &head.flat else {
                                return Err(error("invalid orderless single selection"));
                            };
                            Expr::call_with_shared_args(flat.clone(), selected)
                        }
                    };
                    vec![Test::Node(node.clone(), selected)]
                }
                MatcherArg::Sequence(spec) => super::arguments::sequence_tests(spec, &selected),
                MatcherArg::PatternSequenceGroup(items) if head.flat.is_none() => {
                    vec![Test::Argument(Box::new(Argument::Ordered(
                        items.clone(),
                        selected,
                    )))]
                }
                MatcherArg::PatternSequenceGroup(items)
                | MatcherArg::OrderlessPatternSequenceGroup(items) => {
                    let inner = Head {
                        flat: head.flat.clone(),
                        one_identity: head.one_identity,
                        orderless: matches!(&arg, MatcherArg::OrderlessPatternSequenceGroup(_)),
                    };
                    vec![inner.rest(items.clone(), selected)]
                }
                MatcherArg::Optional(_) => return Err(error("unsupported nested optional group")),
            };
            actions.push(head.rest(patterns.clone(), rest));
            choices.push(actions);
        }
        if let Some(default) = default {
            let MatcherArg::Single(node) = arg else {
                return Err(error("unsupported optional matcher group"));
            };
            choices.push(vec![
                Test::Argument(Box::new(Argument::Optional(node, default))),
                head.rest(patterns, values),
            ]);
        }
        self.choices(choices);
        Ok(())
    }
}
