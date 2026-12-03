use super::*;

#[derive(Clone, rum_derive::FrameRootTrace)]
pub(super) enum Test {
    Node(MatcherNode, Expr),
    Bind(Symbol, Expr),
    Guard(Expr),
    Predicate(Expr, Expr),
    Answer,
    ArityMismatch,
    Argument(Box<super::arguments::Argument>),
}

impl Reconstruction {
    pub(super) fn begin_match(&mut self, s: &Session, pattern: &Expr, value: Expr) {
        let node = s.compile_matcher_for_expr(pattern);
        self.begin_compiled_match(node, s.normalize_match_expr(&value));
    }

    pub(super) fn begin_compiled_match(&mut self, node: MatcherNode, value: Expr) {
        self.bindings.clear();
        self.matched = true;
        self.work.push(Work::Boolean);
        self.work.push(Work::Match(Test::Node(node, value)));
    }

    pub(super) fn test(
        &mut self,
        s: &Session,
        test: Test,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        match test {
            Test::Argument(arg) => return self.run_argument(s, *arg, values),
            _ if !self.matched => return Ok(()),
            Test::ArityMismatch => self.matched = false,
            Test::Answer => self.matched = is_system_symbol_name(&pop(values, self.base)?, "True"),
            Test::Bind(name, value) => {
                self.matched = bind_pattern_name(&name, value, &mut self.bindings)
            }
            Test::Guard(expr) => {
                self.work.push(Work::Match(Test::Answer));
                self.work
                    .push(Work::Eval(substitute_bindings(&expr, &self.bindings)));
            }
            Test::Predicate(f, v) => {
                self.work.push(Work::Match(Test::Answer));
                self.work.push(Work::Eval(Expr::call(f, vec![v])));
            }
            Test::Node(node, value) => match node {
                MatcherNode::Exact(pattern) => self.matched = pattern == value,
                MatcherNode::Blank { head_constraint } => {
                    self.matched = match_blank(head_constraint.as_ref(), &value)
                }
                MatcherNode::Named { name, inner } => {
                    self.work.push(Work::Match(Test::Bind(name, value.clone())));
                    self.work.push(Work::Match(Test::Node(*inner, value)));
                }
                MatcherNode::Condition { inner, condition } => {
                    self.work.push(Work::Match(Test::Guard(condition)));
                    self.work.push(Work::Match(Test::Node(*inner, value)));
                }
                MatcherNode::DefinitionCondition(plan) => {
                    if s.option_value_scope_for_definition(&plan.lhs, &value)
                        .is_some()
                    {
                        return Err(error("unsupported VM rule option scope"));
                    }
                    for guard in plan.guards.into_vec().into_iter().rev() {
                        self.work.push(Work::Match(Test::Guard(guard)));
                    }
                    self.work.push(Work::Match(Test::Node(plan.inner, value)));
                }
                MatcherNode::PatternTest { inner, test } => {
                    self.work
                        .push(Work::Match(Test::Predicate(test, value.clone())));
                    self.work.push(Work::Match(Test::Node(*inner, value)));
                }
                MatcherNode::Call { head, args } => {
                    let flat = matcher_head_has_attribute(&head, s, Attribute::Flat);
                    let orderless = matcher_head_has_attribute(&head, s, Attribute::Orderless);
                    let one_identity = matcher_head_has_attribute(&head, s, Attribute::OneIdentity);
                    let Expr::Call {
                        head: candidate_head,
                        args: parts,
                    } = value
                    else {
                        self.matched = false;
                        return Ok(());
                    };
                    if flat || orderless {
                        let state = super::attributed::Head {
                            flat: flat.then(|| candidate_head.as_ref().clone()),
                            orderless,
                            one_identity,
                        };
                        self.argument(super::arguments::Argument::Attributed(state, args, parts));
                        self.work
                            .push(Work::Match(Test::Node(*head, candidate_head.into_owned())));
                        return Ok(());
                    }
                    if !args.iter().all(|arg| matches!(arg, MatcherArg::Single(_))) {
                        self.argument(super::arguments::Argument::Ordered(args, parts));
                        self.work
                            .push(Work::Match(Test::Node(*head, candidate_head.into_owned())));
                        return Ok(());
                    }
                    if args.len() != parts.len() {
                        // The ordered matcher visits the common prefix before discovering
                        // a missing or surplus argument. Its guards can suspend.
                        self.work.push(Work::Match(Test::ArityMismatch));
                    }
                    for (arg, item) in args.into_iter().zip(parts.iter()).rev() {
                        if let MatcherArg::Single(node) = arg {
                            self.work.push(Work::Match(Test::Node(node, item.clone())));
                        }
                    }
                    self.work
                        .push(Work::Match(Test::Node(*head, candidate_head.into_owned())));
                }
                MatcherNode::Alternatives(nodes) => self.choices(
                    nodes
                        .into_iter()
                        .map(|n| vec![Test::Node(n, value.clone())])
                        .collect(),
                ),
                MatcherNode::Except { excluded, inner } => {
                    self.argument(super::arguments::Argument::Except(
                        *inner,
                        value.clone(),
                        self.bindings.clone(),
                    ));
                    self.work.push(Work::Match(Test::Node(*excluded, value)));
                }
                MatcherNode::KeyValuePattern(entries) => {
                    match keyed_entry_forms_from_expr(&value) {
                        Some(values) => {
                            self.argument(super::arguments::Argument::Keys(entries, values))
                        }
                        None => self.matched = false,
                    }
                }
            },
        }
        Ok(())
    }
}

pub(super) fn visit_capacity(node: &MatcherNode, v: &mut dyn FrameRootVisitor) {
    visit_parts(vec![Part::Node(node)], v);
}

pub(super) fn visit_args(args: &Vec<MatcherArg>, v: &mut dyn FrameRootVisitor) {
    v.visit_vm_capacity(args.capacity(), size_of::<MatcherArg>());
    visit_parts(args.iter().map(Part::Argument).collect(), v);
}

enum Part<'a> {
    Node(&'a MatcherNode),
    Argument(&'a MatcherArg),
}

fn visit_parts(mut pending: Vec<Part<'_>>, v: &mut dyn FrameRootVisitor) {
    use Part::{Argument, Node};
    while let Some(part) = pending.pop() {
        match part {
            Node(MatcherNode::Exact(_) | MatcherNode::Blank { .. }) => (),
            Node(
                MatcherNode::Named { inner, .. }
                | MatcherNode::PatternTest { inner, .. }
                | MatcherNode::Condition { inner, .. },
            ) => {
                v.visit_vm_capacity(1, std::mem::size_of_val(inner.as_ref()));
                pending.push(Node(inner));
            }
            Node(MatcherNode::DefinitionCondition(plan)) => {
                v.visit_vm_capacity(1, std::mem::size_of_val(plan.as_ref()));
                v.visit_vm_capacity(plan.guards.len(), size_of::<Expr>());
                pending.push(Node(&plan.inner));
            }
            Node(MatcherNode::Except { excluded, inner }) => {
                v.visit_vm_capacity(2, size_of::<MatcherNode>());
                pending.extend([Node(excluded), Node(inner)]);
            }
            Node(MatcherNode::Alternatives(nodes)) => {
                v.visit_vm_capacity(nodes.capacity(), size_of::<MatcherNode>());
                pending.extend(nodes.iter().map(Node));
            }
            Node(MatcherNode::KeyValuePattern(entries)) => {
                v.visit_vm_capacity(
                    entries.capacity(),
                    size_of::<(MatcherNode, MatcherNode, bool)>(),
                );
                for (key, value, _) in entries {
                    pending.extend([Node(key), Node(value)]);
                }
            }
            Node(MatcherNode::Call { head, args }) => {
                v.visit_vm_capacity(1, size_of::<MatcherNode>());
                v.visit_vm_capacity(args.capacity(), size_of::<MatcherArg>());
                pending.push(Node(head));
                pending.extend(args.iter().map(Argument));
            }
            Argument(MatcherArg::Single(node)) => pending.push(Node(node)),
            Argument(MatcherArg::Sequence(spec)) => {
                v.visit_vm_capacity(spec.checks.capacity(), size_of::<SequencePatternCheck>());
                pending.push(Node(&spec.matcher));
            }
            Argument(MatcherArg::Optional(spec)) => {
                v.visit_vm_capacity(1, size_of::<MatcherArg>());
                pending.push(Argument(&spec.inner));
            }
            Argument(
                MatcherArg::PatternSequenceGroup(args)
                | MatcherArg::OrderlessPatternSequenceGroup(args),
            ) => {
                v.visit_vm_capacity(args.capacity(), size_of::<MatcherArg>());
                pending.extend(args.iter().map(Argument));
            }
        }
    }
}
