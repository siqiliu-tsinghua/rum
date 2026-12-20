//! Flat and Orderless calls consume candidate partitions in the matcher order.
use super::arguments::{Argument, sequence_tests};
use super::matching::Test;
use super::partitions::Partitions;
use super::*;

#[derive(Clone, Default, FrameRootTrace)]
pub(super) struct Head {
    pub flat: Option<Expr>,
    pub orderless: bool,
    pub one_identity: bool,
    /// Logical Orderless choice frames enclosing this suffix.
    pub depth: usize,
}

impl Head {
    pub(super) fn rest(&self, patterns: Vec<MatcherArg>, parts: SharedArgs) -> Test {
        if self.orderless || self.flat.is_some() {
            Test::Argument(Box::new(Argument::Attributed(
                self.clone(),
                patterns,
                parts,
            )))
        } else {
            super::arguments::ordered(patterns, parts)
        }
    }

    /// Match just the selected values. In particular, an orderless optional
    /// default is already selected; it must not start a fresh partition search.
    pub(super) fn selected(&self, mut arg: &MatcherArg, parts: SharedArgs) -> Vec<Test> {
        while let MatcherArg::Optional(optional) = arg {
            if parts.is_empty() {
                return vec![Test::Argument(Box::new(Argument::Optional(
                    self.clone(),
                    optional.clone(),
                )))];
            }
            arg = &optional.inner;
        }
        match arg {
            MatcherArg::Single(node) => {
                let value = match (parts.as_ref(), &self.flat) {
                    ([one], _) => one.clone(),
                    ([_, _, ..], Some(flat)) => Expr::call_with_shared_args(flat.clone(), parts),
                    _ => return vec![Test::ArityMismatch],
                };
                vec![Test::Node(node.clone(), value)]
            }
            MatcherArg::Sequence(spec)
                if parts.len() >= spec.min_len
                    && spec.max_len.is_none_or(|max| parts.len() <= max) =>
            {
                sequence_tests(spec, &parts)
            }
            MatcherArg::PatternSequenceGroup(items)
            | MatcherArg::OrderlessPatternSequenceGroup(items) => {
                let inner = Head {
                    orderless: matches!(arg, MatcherArg::OrderlessPatternSequenceGroup(_)),
                    ..self.clone()
                };
                vec![inner.rest(items.clone(), parts)]
            }
            _ => vec![Test::ArityMismatch],
        }
    }
}

impl Reconstruction {
    /// A nested matcher executes before the enclosing suffix. When collecting
    /// all matches that suffix is also part of each saved choice point.
    pub(super) fn enclosing_depth(&self) -> usize {
        self.work
            .iter()
            .rev()
            .find_map(|work| match work {
                Work::Match(Test::Argument(arg)) => match &**arg {
                    Argument::Attributed(head, ..) => Some(head.depth),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or(0)
    }

    pub(super) fn attributed(
        &mut self,
        head: Head,
        mut patterns: Vec<MatcherArg>,
        values: SharedArgs,
    ) {
        if patterns.is_empty() {
            self.matched = values.is_empty();
            return;
        }
        let arg = patterns.remove(0);
        match arg {
            MatcherArg::Optional(spec) => return self.optional(head, spec, patterns, values),
            MatcherArg::PatternSequenceGroup(mut group)
            | MatcherArg::OrderlessPatternSequenceGroup(mut group)
                if !head.orderless =>
            {
                group.extend(patterns);
                self.argument(Argument::Attributed(head, group, values));
                return;
            }
            _ => (),
        }
        let plan = Partitions::new(head, arg, patterns, values, self.collection.is_some());
        self.try_choice(Branches::Partitions(Box::new(plan)), self.bindings.clone());
    }
}
