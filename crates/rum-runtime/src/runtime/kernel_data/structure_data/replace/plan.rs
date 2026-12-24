use super::positions::{Positions, Walker};
use super::*;

impl ContinuationValue for Vec<ReplacePartTarget> {
    fn into_continuation_expr(self) -> Expr {
        Expr::call(
            system_expr("InternalContinuationReplacePartTargets"),
            self.into_iter()
                .map(|target| {
                    Expr::call(
                        system_expr("List"),
                        vec![
                            replace_part_position_expr(&target.path),
                            target.rhs,
                            system_expr(if target.delayed { "True" } else { "False" }),
                        ],
                    )
                })
                .collect(),
        )
    }

    fn from_continuation_expr(expr: Expr) -> Self {
        match expr {
            Expr::Call { head, args }
                if is_system_symbol_name(&head, "InternalContinuationReplacePartTargets") =>
            {
                args.into_iter()
                    .map(|item| match item {
                        Expr::Call { head, args }
                            if is_system_symbol_name(&head, "List") && args.len() == 3 =>
                        {
                            let mut parts = args.into_iter();
                            let path_expr = parts
                                .next()
                                .expect("replace-part target payload stores a path");
                            let rhs = parts
                                .next()
                                .expect("replace-part target payload stores a rhs");
                            let delayed_expr = parts
                                .next()
                                .expect("replace-part target payload stores a delayed flag");

                            ReplacePartTarget {
                                path: replace_part_path_from_expr(path_expr),
                                rhs,
                                delayed: is_system_symbol_name(&delayed_expr, "True"),
                            }
                        }
                        other => {
                            panic!("unexpected continuation item for ReplacePartTarget: {other:?}")
                        }
                    })
                    .collect()
            }
            other => panic!("unexpected continuation payload for ReplacePartTarget: {other:?}"),
        }
    }
}

pub(super) fn build_replace_plan_from_targets(targets: Vec<ReplacePartTarget>) -> ReplacePlanNode {
    let mut root = ReplacePlanNode::default();
    for target in targets {
        insert_replace_plan_target(
            &mut root,
            &target.path,
            ReplacePlanAction::Immediate(target.rhs),
        );
    }

    root
}

fn replace_part_rule_is_merge_safe(rule: &ReplacePartRule) -> bool {
    // Pattern matching can run user code. Finish a head edit before looking
    // up later selectors, since the call can become or cease to be an Association.
    rule.position_specs.iter().all(|spec| match spec {
        ReplacePartPositionSpec::Exact(selectors) => {
            !matches!(
                selectors.last(),
                Some(PartSelector::Single(AtomicPartSpec::Index(0)))
            ) && selectors
                .iter()
                .all(|selector| matches!(selector, PartSelector::Single(_)))
        }
        ReplacePartPositionSpec::Pattern(_) => false,
    })
}

impl Walker<'_> {
    pub(super) fn exact_targets(
        &mut self,
        expr: &Expr,
        plan: Option<&ReplacePlanNode>,
        positions: Positions<'_>,
        rhs: &Expr,
        delayed: bool,
        targets: &mut Vec<ReplacePartTarget>,
    ) -> Result<(), EvalError> {
        self.collect(expr, plan, positions, targets, |budget, path| {
            Ok(ReplacePartTarget {
                path,
                rhs: budget.copy(rhs)?,
                delayed,
            })
        })?;
        Ok(())
    }
}

impl Session {
    pub(super) fn apply_exact_replace_part_batch(
        &mut self,
        expr: Expr,
        rules: &[ReplacePartRule],
        index: &mut usize,
    ) -> Result<Expr, EvalError> {
        let mut plan = ReplacePlanNode::default();
        let mut walker = Walker::batch(self);
        let mut targets = Vec::new();
        while let Some(rule) = rules
            .get(*index)
            .filter(|rule| replace_part_rule_is_merge_safe(rule))
        {
            for spec in &rule.position_specs {
                if let ReplacePartPositionSpec::Exact(selectors) = spec {
                    walker.exact_targets(
                        &expr,
                        Some(&plan),
                        Positions::Exact(selectors, rule.heads),
                        &rule.rhs,
                        rule.delayed,
                        &mut targets,
                    )?;
                }
            }
            // All selectors of one rule see the same input. Install shorter
            // paths last so an ancestor supersedes its own descendants.
            // Later rules may still descend into a previous replacement.
            if rule.position_specs.len() > 1 {
                targets.sort_unstable_by_key(|target| std::cmp::Reverse(target.path.len()));
            }
            for target in targets.drain(..) {
                let mut node = &mut plan;
                for component in target.path {
                    node = node.children.entry(component).or_default();
                }
                node.action = Some(ReplacePlanAction::Immediate(target.rhs));
                node.children.clear();
            }
            *index += 1;
            if *index % 256 == 0 {
                self.poll_vm_wake()?;
            }
        }
        drop(walker);
        self.apply_replace_plan_owned(expr, plan)
    }
}

pub(super) fn insert_replace_plan_target(
    mut node: &mut ReplacePlanNode,
    path: &[isize],
    action: ReplacePlanAction,
) {
    for component in path {
        if node.action.is_some() {
            return;
        }
        node = node.children.entry(*component).or_default();
    }
    node.action = Some(action);
    node.children.clear();
}

pub(super) fn wrap_replace_part_pattern_position(pattern: Expr) -> Expr {
    if replace_part_pattern_is_explicit_list(&pattern) {
        pattern
    } else {
        Expr::call(system_expr("List"), vec![pattern])
    }
}

fn replace_part_pattern_is_explicit_list(expr: &Expr) -> bool {
    match expr {
        Expr::Call { head, .. } if is_system_symbol_name(head, heads::structure::LIST) => true,
        Expr::Call { head, args }
            if is_system_symbol_name(head, heads::patterns::PATTERN) && args.len() == 2 =>
        {
            replace_part_pattern_is_explicit_list(&args[1])
        }
        Expr::Call { head, args }
            if is_system_symbol_name(head, heads::patterns::PATTERN_TEST) && args.len() == 2 =>
        {
            replace_part_pattern_is_explicit_list(&args[0])
        }
        Expr::Call { head, args }
            if is_system_symbol_name(head, heads::patterns::CONDITION) && args.len() == 2 =>
        {
            replace_part_pattern_is_explicit_list(&args[0])
        }
        Expr::Call { head, args }
            if is_system_symbol_name(head, heads::patterns::OPTIONAL) && !args.is_empty() =>
        {
            replace_part_pattern_is_explicit_list(&args[0])
        }
        Expr::Call { head, args } if is_system_symbol_name(head, heads::patterns::ALTERNATIVES) => {
            !args.is_empty() && args.iter().all(replace_part_pattern_is_explicit_list)
        }
        _ => false,
    }
}

pub(super) fn replace_part_pattern_includes_heads(
    pattern: &Expr,
    heads: ReplacePartHeadsMode,
) -> bool {
    match heads {
        ReplacePartHeadsMode::Include => true,
        ReplacePartHeadsMode::Exclude => false,
        ReplacePartHeadsMode::Automatic => replace_part_pattern_mentions_explicit_zero(pattern),
    }
}

fn replace_part_pattern_mentions_explicit_zero(expr: &Expr) -> bool {
    if expr_as_signed_isize(expr) == Some(0) {
        return true;
    }

    match expr {
        Expr::Atom(_) => false,
        Expr::Call { head, args } => {
            replace_part_pattern_mentions_explicit_zero(head)
                || args.iter().any(replace_part_pattern_mentions_explicit_zero)
        }
    }
}

pub(super) fn replace_part_position_expr(path: &[isize]) -> Expr {
    Expr::call(
        system_expr("List"),
        path.iter()
            .map(|component| Expr::integer(BigInt::from(*component)))
            .collect(),
    )
}

fn replace_part_path_from_expr(expr: Expr) -> Vec<isize> {
    match expr {
        Expr::Call { head, args } if is_system_symbol_name(&head, heads::structure::LIST) => args
            .into_iter()
            .map(|component| {
                expr_as_signed_isize(&component)
                    .expect("replace-part continuation paths should store integers")
            })
            .collect(),
        other => panic!("replace-part continuation paths should use List expressions: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_plan_resolves_duplicates_and_prefixes_during_insertion() {
        let plan = build_replace_plan_from_targets(vec![
            target(&[1, 1], 1),
            target(&[1], 2),
            target(&[1, 2], 3),
            target(&[2], 4),
            target(&[2], 5),
        ]);

        assert_eq!(plan.children.len(), 2);
        let first = &plan.children[&1];
        assert_eq!(first.action, Some(action(2)));
        assert!(first.children.is_empty());
        assert_eq!(plan.children[&2].action, Some(action(5)));
    }

    #[test]
    fn root_target_discards_existing_and_later_descendants() {
        let plan =
            build_replace_plan_from_targets(vec![target(&[1], 1), target(&[], 2), target(&[2], 3)]);

        assert_eq!(plan.action, Some(action(2)));
        assert!(plan.children.is_empty());
    }

    fn target(path: &[isize], rhs: i64) -> ReplacePartTarget {
        ReplacePartTarget {
            path: path.to_vec(),
            rhs: Expr::integer(BigInt::from(rhs)),
            delayed: false,
        }
    }

    fn action(rhs: i64) -> ReplacePlanAction {
        ReplacePlanAction::Immediate(Expr::integer(BigInt::from(rhs)))
    }
}
