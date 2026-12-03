//! Choice points retain the bindings from before an argument or alternative.
//! Each candidate runs on the existing match stack, including its suffix.
use super::matching::Test;
use super::*;

#[derive(Clone, FrameRootTrace)]
pub(super) enum Argument {
    Ordered(Vec<MatcherArg>, SharedArgs),
    Attributed(super::attributed::Head, Vec<MatcherArg>, SharedArgs),
    Keys(
        Vec<(MatcherNode, MatcherNode, bool)>,
        Vec<AssociationEntryForm>,
    ),

    Retry(Branches, SymbolExprMap),
    Except(MatcherNode, Expr, SymbolExprMap),
    Optional(MatcherNode, CompiledOptionalDefault),
    DefaultValue(MatcherNode),
    DefaultRhs(Expr, MatcherNode),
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
            _ if !self.matched => (),
            Argument::Attributed(head, patterns, parts) => {
                self.attributed(head, patterns, parts)?
            }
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
            Argument::Ordered(mut patterns, parts) => {
                if patterns.is_empty() {
                    self.matched = parts.is_empty();
                    return Ok(());
                }
                let first = patterns.remove(0);
                match first {
                    MatcherArg::Single(node) => {
                        if let Some((first, rest)) = parts.split_first() {
                            self.argument(Argument::Ordered(patterns, rest.to_vec().into()));
                            self.work.push(Work::Match(Test::Node(node, first.clone())));
                        } else {
                            self.matched = false;
                        }
                    }
                    MatcherArg::Optional(optional) => {
                        let MatcherArg::Single(node) = *optional.inner else {
                            return Err(error("unsupported grouped optional argument"));
                        };
                        let mut choices = Vec::new();
                        if let Some((first, rest)) = parts.split_first() {
                            choices.push(vec![
                                Test::Node(node.clone(), first.clone()),
                                ordered(patterns.clone(), rest),
                            ]);
                        }
                        choices.push(vec![
                            Test::Argument(Box::new(Argument::Optional(node, optional.default))),
                            ordered(patterns, &parts),
                        ]);
                        self.choices(choices);
                    }
                    MatcherArg::Sequence(spec) => {
                        let remaining = min_required_matcher_arg_count(&patterns);
                        let max = parts
                            .len()
                            .checked_sub(remaining)
                            .map(|n| n.min(spec.max_len.unwrap_or(n)));
                        let Some(max) = max.filter(|&n| n >= spec.min_len) else {
                            self.matched = false;
                            return Ok(());
                        };
                        let branches = Branches::lengths(spec, patterns, parts, max);
                        self.try_choice(branches, self.bindings.clone());
                    }
                    MatcherArg::PatternSequenceGroup(mut group) => {
                        group.extend(patterns);
                        self.argument(Argument::Ordered(group, parts));
                    }
                    MatcherArg::OrderlessPatternSequenceGroup(_) => {
                        return Err(error("unsupported orderless pattern sequence"));
                    }
                }
            }
            Argument::Optional(node, default) => match default {
                CompiledOptionalDefault::Explicit(value) => {
                    self.work.push(Work::Match(Test::Node(node, value)))
                }
                CompiledOptionalDefault::UnavailableImplicit => self.matched = false,
                CompiledOptionalDefault::Implicit { head, position } => {
                    let symbol = Symbol::system("Default");
                    let Some(d) = s.definitions.get(&symbol) else {
                        self.matched = false;
                        return Ok(());
                    };
                    let mut choices = Vec::new();
                    for args in [
                        vec![head.clone(), Expr::integer(position.into())],
                        vec![head],
                    ] {
                        let lhs = Expr::call(system_expr("Default"), args);
                        for r in d.down_values.iter().filter(|r| r.lhs == lhs) {
                            let mut actions: Vec<_> =
                                r.guards.iter().cloned().map(Test::Guard).collect();
                            actions.push(Test::Argument(Box::new(Argument::DefaultRhs(
                                r.rhs.clone(),
                                node.clone(),
                            ))));
                            choices.push(actions);
                        }
                    }
                    self.choices(choices);
                }
            },
            Argument::DefaultRhs(rhs, node) => {
                self.argument(Argument::DefaultValue(node));
                self.work.push(Work::Eval(rhs));
            }
            Argument::DefaultValue(node) => self
                .work
                .push(Work::Match(Test::Node(node, pop(values, self.base)?))),
        }
        Ok(())
    }
}

pub(super) fn ordered(patterns: Vec<MatcherArg>, values: &[Expr]) -> Test {
    Test::Argument(Box::new(Argument::Ordered(
        patterns,
        values.to_vec().into(),
    )))
}

pub(super) fn sequence_tests(spec: &CompiledSequencePattern, items: &[Expr]) -> Vec<Test> {
    let mut actions: Vec<_> = items
        .iter()
        .map(|v| Test::Node(spec.matcher.clone(), v.clone()))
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
