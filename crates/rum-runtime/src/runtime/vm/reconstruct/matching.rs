use super::keys::Keys;
use super::*;

#[derive(Clone, rum_derive::FrameRootTrace)]
pub(super) enum Test {
    Node(MatcherNode, Expr),
    Item(MatcherNode, Expr),
    Restore(SymbolExprMap),
    Bind(Symbol, Expr),
    Guard(Expr),
    ScopedGuard(Expr, OptionValueScope),
    DefaultGuard(Expr),
    MatchLimit,
    Predicate(Expr, Expr),
    Answer(usize),
    ArityMismatch,
    Argument(Box<super::arguments::Argument>),
    // Even the empty key suffix consumes one guest turn.
    Keys(Option<Keys>),
    KeyRetry(Keys),
}

impl Reconstruction {
    pub(super) fn begin_match(&mut self, s: &Session, pattern: &Expr, value: Expr) {
        let node = compile_prepared_pattern(s, pattern);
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
            Test::Keys(Some(keys)) => self.key_entry(keys),
            Test::Keys(None) => (),
            Test::KeyRetry(keys) => self.retry_key(keys),
            Test::Restore(saved) => self.bindings = saved,
            _ if !self.matched => return Ok(()),
            Test::Item(matcher, value) => {
                // Repeated[p] tests every element with the *incoming* bindings.
                // Only an outer sequence binder captures the whole slice.
                self.work
                    .push(Work::Match(Test::Restore(self.bindings.clone())));
                self.work.push(Work::Match(Test::Node(matcher, value)));
            }
            Test::MatchLimit => {
                return Err(EvalError::MatchRecursionLimitExceeded {
                    limit: Session::VM_ORDERLESS_LIMIT,
                });
            }
            Test::ArityMismatch => self.matched = false,
            Test::DefaultGuard(expr) => {
                self.work.push(Work::Match(Test::Answer(values.len())));
                self.work.push(Work::EvalGuard(expr));
            }
            Test::Answer(base) => {
                self.matched = is_system_symbol_name(&answer(values, base)?, "True")
            }
            Test::Bind(name, value) => {
                self.matched = bind_pattern_name(&name, value, &mut self.bindings)
            }
            Test::Guard(expr) => self.guard(expr, None, values.len()),
            Test::ScopedGuard(expr, scope) => self.guard(expr, Some(scope), values.len()),
            Test::Predicate(f, v) => {
                self.work.push(Work::Match(Test::Answer(values.len())));
                self.work.push(Work::EvalGuard(Expr::call(f, vec![v])));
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
                    // Capture before the inner match, but do not expose the
                    // option scope to its predicates or to a declining branch.
                    let scope = s.option_value_scope_for_definition(&plan.lhs, &value);
                    for guard in plan.guards.into_vec().into_iter().rev() {
                        let test = match &scope {
                            None => Test::Guard(guard),
                            Some(scope) => Test::ScopedGuard(guard, scope.clone()),
                        };
                        self.work.push(Work::Match(test));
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
                    // OneIdentity only applies to an exact symbol head. On a
                    // head miss the *entire* value is the sole operand. Do not
                    // retry a same-head call after its arguments decline.
                    let (candidate_head, parts) = match (&*head, value) {
                        (MatcherNode::Exact(h), value)
                            if one_identity
                                && !matches!(&value, Expr::Call { head, .. } if head.as_ref() == h) =>
                        {
                            (h.clone(), SharedArgs::new(vec![value]))
                        }
                        (_, Expr::Call { head, args }) => (head.into_owned(), args),
                        _ => {
                            self.matched = false;
                            return Ok(());
                        }
                    };
                    if flat || orderless {
                        let state = super::attributed::Head {
                            flat: flat.then(|| candidate_head.clone()),
                            orderless,
                            one_identity,
                            depth: self.enclosing_depth(),
                        };
                        self.argument(super::arguments::Argument::Attributed(state, args, parts));
                        self.work
                            .push(Work::Match(Test::Node(*head, candidate_head)));
                        return Ok(());
                    }
                    if !args.iter().all(|arg| matches!(arg, MatcherArg::Single(_))) {
                        self.work
                            .push(Work::Match(super::arguments::ordered(args, parts)));
                        self.work
                            .push(Work::Match(Test::Node(*head, candidate_head)));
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
                        .push(Work::Match(Test::Node(*head, candidate_head)));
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
                        Some(values) => self
                            .work
                            .push(Work::Match(Test::Keys(Some(Keys::new(entries, values))))),
                        None => self.matched = false,
                    }
                }
            },
        }
        Ok(())
    }

    fn guard(&mut self, expr: Expr, scope: Option<OptionValueScope>, base: usize) {
        self.work.push(Work::Match(Test::Answer(base)));
        self.option_scope = scope;
        self.work
            .push(Work::EvalGuard(substitute_bindings(&expr, &self.bindings)));
    }
}

pub(super) fn answer(values: &mut Vec<Expr>, base: usize) -> Result<Expr, EvalError> {
    if values.len().checked_sub(base) != Some(1) {
        return Err(error("invalid matcher answer slot"));
    }
    pop(values, base)
}

pub(super) fn visit_capacity(node: &MatcherNode, v: &mut dyn FrameRootVisitor) {
    visit_parts(vec![Part::Node(node)], v);
}

pub(super) fn visit_arg(arg: &MatcherArg, v: &mut dyn FrameRootVisitor) {
    visit_parts(vec![Part::Argument(arg)], v);
}

pub(super) fn visit_args(args: &Vec<MatcherArg>, v: &mut dyn FrameRootVisitor) {
    visit_arg_storage(args.iter(), args.capacity(), v);
}

pub(super) fn visit_arg_storage<'a>(
    args: impl Iterator<Item = &'a MatcherArg>,
    capacity: usize,
    v: &mut dyn FrameRootVisitor,
) {
    v.visit_vm_capacity(capacity, size_of::<MatcherArg>());
    visit_parts(args.map(Part::Argument).collect(), v);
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

/// Compile a prepared pattern, constructing the canonical `Blank[atom]` node
/// directly. `compile_matcher_for_expr` first normalizes the pattern; for a
/// `Blank` whose head has no Flat/Orderless attributes, the single atomic
/// argument cannot be rewritten and the normalizer never enters its observed
/// argument path, so this node is the compiler's node. Any other pattern (or
/// a nondefault head attribute) keeps the general compiler.
pub(super) fn compile_prepared_pattern(s: &Session, pattern: &Expr) -> MatcherNode {
    prepared_blank_matcher(s, pattern).unwrap_or_else(|| s.compile_matcher_for_expr(pattern))
}

#[inline]
fn prepared_blank_matcher(s: &Session, pattern: &Expr) -> Option<MatcherNode> {
    let constraint = prepared_blank_constraint(s, pattern)?;
    Some(MatcherNode::Blank {
        head_constraint: Some(constraint.clone()),
    })
}

fn prepared_blank_constraint<'a>(s: &Session, pattern: &'a Expr) -> Option<&'a Expr> {
    let Expr::Call { head, args } = pattern else {
        return None;
    };
    if !matches!(matcher_pattern_head(head), Some(MatcherPatternHead::Blank)) {
        return None;
    }
    if args.len() != 1 {
        return None;
    }
    let constraint = &args[0];
    if !matches!(constraint, Expr::Atom(_)) {
        return None;
    }
    let attributes = s.attribute_set_for_head(head);
    if attributes.contains(Attribute::Flat) || attributes.contains(Attribute::Orderless) {
        return None;
    }
    Some(constraint)
}

/// A `Blank[atom]` pattern whose head attributes admit the direct node, with
/// the attribute verdict taken once when the scan is configured. Atom
/// normalization is the identity, so `matches` equals the general
/// compiled-match path for an atom candidate without cloning it; any other
/// candidate returns `None`.
#[derive(Clone, rum_derive::FrameRootTrace)]
pub(super) struct PreparedBlank {
    head_constraint: Expr,
}

impl PreparedBlank {
    pub(super) fn new(s: &Session, pattern: &Expr) -> Option<Self> {
        prepared_blank_constraint(s, pattern).map(|constraint| Self {
            head_constraint: constraint.clone(),
        })
    }

    pub(super) fn matches(&self, value: &Expr) -> Option<bool> {
        if !matches!(value, Expr::Atom(_)) {
            return None;
        }
        Some(match_blank(Some(&self.head_constraint), value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(constraint: Option<Expr>) -> Expr {
        Expr::call(system_expr("Blank"), constraint.into_iter().collect())
    }

    #[test]
    fn prepared_blank_matcher_is_the_general_compilers_node() {
        let session = Session::new();
        let patterns = [
            blank(Some(system_expr("String"))),
            blank(Some(system_expr("Integer"))),
            blank(Some(Expr::small_integer(1))),
            blank(None),
            Expr::call(
                system_expr("Blank"),
                vec![system_expr("String"), system_expr("Integer")],
            ),
            blank(Some(Expr::call(system_expr("f"), vec![system_expr("x")]))),
            Expr::call(system_expr("f"), vec![system_expr("x")]),
            system_expr("x"),
        ];
        for pattern in patterns {
            assert_eq!(
                compile_prepared_pattern(&session, &pattern),
                session.compile_matcher_for_expr(&pattern),
                "{pattern}"
            );
        }
    }

    #[test]
    fn prepared_blank_is_used_only_for_an_atomic_constraint() {
        let session = Session::new();
        let fast = |pattern: &Expr| prepared_blank_matcher(&session, pattern).is_some();
        assert!(fast(&blank(Some(system_expr("String")))));
        assert!(fast(&blank(Some(system_expr("Integer")))));
        assert!(!fast(&blank(None)));
        assert!(!fast(&Expr::call(
            system_expr("Blank"),
            vec![system_expr("String"), system_expr("Integer")]
        )));
        assert!(!fast(&blank(Some(Expr::call(
            system_expr("f"),
            vec![system_expr("x")]
        )))));
        assert!(!fast(&Expr::call(system_expr("f"), vec![system_expr("x")])));
        assert!(!fast(&system_expr("x")));
    }

    #[test]
    fn prepared_blank_falls_back_when_blank_normalizes_arguments() {
        let mut session = Session::new();
        let blank_symbol = expr_as_symbol(&system_expr("Blank")).unwrap().clone();
        session.set_attribute_set_for_symbol(
            blank_symbol,
            AttributeSet::from_attribute(Attribute::Orderless),
        );
        let pattern = blank(Some(system_expr("String")));
        assert!(prepared_blank_matcher(&session, &pattern).is_none());
        assert_eq!(
            compile_prepared_pattern(&session, &pattern),
            session.compile_matcher_for_expr(&pattern)
        );
    }
}
