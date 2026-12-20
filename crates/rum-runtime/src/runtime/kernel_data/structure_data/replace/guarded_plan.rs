use super::plan::insert_replace_plan_target;
use super::*;
use std::collections::HashMap;

pub(super) fn build_guarded_replace_plan_from_targets(
    targets: Vec<GuardedReplacePartTarget>,
    rules: &[ReplacePartRule],
) -> ReplacePlanNode {
    let mut root = ReplacePlanNode::default();
    for target in targets {
        if target.state != GuardedReplacePartTargetState::Accepted {
            continue;
        }

        let rule = &rules[target.rule_index];
        insert_replace_plan_target(
            &mut root,
            &target.path,
            ReplacePlanAction::Immediate(substitute_rule_bindings(&rule.rhs, &target.bindings)),
        );
    }

    root
}

pub(super) fn append_guarded_replace_part_exact_targets(
    expr: &Expr,
    selectors: &[PartSelector],
    heads: ReplacePartHeadsMode,
    rule_index: usize,
    targets: &mut Vec<GuardedReplacePartTarget>,
) {
    append_guarded_replace_part_exact_targets_inner(
        expr,
        selectors,
        heads,
        rule_index,
        &mut Vec::new(),
        targets,
    );
}

fn append_guarded_replace_part_exact_targets_inner(
    expr: &Expr,
    selectors: &[PartSelector],
    heads: ReplacePartHeadsMode,
    rule_index: usize,
    path: &mut Vec<isize>,
    targets: &mut Vec<GuardedReplacePartTarget>,
) {
    let Some((selector, rest)) = selectors.split_first() else {
        targets.push(GuardedReplacePartTarget {
            path: path.clone(),
            rule_index,
            bindings: SymbolExprMap::default(),
            option_scope: None,
            state: GuardedReplacePartTargetState::PendingGuard,
        });
        return;
    };

    let mut visit = |components: &[isize], child: &Expr| {
        path.extend_from_slice(components);
        append_guarded_replace_part_exact_targets_inner(
            child, rest, heads, rule_index, path, targets,
        );
        path.truncate(path.len() - components.len());
    };

    match selector {
        PartSelector::Single(AtomicPartSpec::Index(0)) => {
            if !matches!(heads, ReplacePartHeadsMode::Exclude) {
                if let Expr::Call { head, .. } = expr {
                    visit(&[0], head);
                }
            }
        }
        PartSelector::Single(AtomicPartSpec::Index(index)) => {
            if let Expr::Call { args, .. } = expr {
                if let Some(index) = normalize_structural_arg_position(*index, args.len()) {
                    visit(&[index as isize + 1], &args[index]);
                }
            }
        }
        PartSelector::Single(AtomicPartSpec::All) => {
            if let Expr::Call { head, args } = expr {
                if matches!(heads, ReplacePartHeadsMode::Include) {
                    visit(&[0], head);
                }
                for (index, arg) in args.iter().enumerate() {
                    visit(&[index as isize + 1], arg);
                }
            }
        }
        PartSelector::Single(AtomicPartSpec::Span(span)) => {
            if let Some(selected) = select_positioned_parts_for_span(expr, *span) {
                for (component, child) in &selected {
                    visit(&[*component], child);
                }
            }
        }
        PartSelector::Key(key) => {
            if let Some((component, child)) = association_position_and_value_by_key(expr, key) {
                visit(&[component, 2], &child);
            }
        }
        PartSelector::Multi(_) => {
            unreachable!("ReplacePart parsing expands multi-selectors into position specs")
        }
    }
}

pub(super) fn append_guarded_replace_part_pattern_candidates(
    expr: &Expr,
    include_heads: bool,
    rule_index: usize,
    targets: &mut Vec<GuardedReplacePartTarget>,
) -> std::ops::Range<usize> {
    let start = targets.len();
    append_guarded_replace_part_pattern_candidates_inner(
        expr,
        include_heads,
        rule_index,
        Vec::new(),
        targets,
    );
    start..targets.len()
}

fn append_guarded_replace_part_pattern_candidates_inner(
    expr: &Expr,
    include_heads: bool,
    rule_index: usize,
    path: Vec<isize>,
    targets: &mut Vec<GuardedReplacePartTarget>,
) {
    if let Expr::Call { head, args } = expr {
        if include_heads {
            let mut head_path = path.clone();
            head_path.push(0);
            append_guarded_replace_part_pattern_candidates_inner(
                head,
                include_heads,
                rule_index,
                head_path,
                targets,
            );
        }

        for (index, arg) in args.iter().enumerate() {
            let mut child_path = path.clone();
            child_path.push(index as isize + 1);
            append_guarded_replace_part_pattern_candidates_inner(
                arg,
                include_heads,
                rule_index,
                child_path,
                targets,
            );
        }
    }

    targets.push(GuardedReplacePartTarget {
        path,
        rule_index,
        bindings: SymbolExprMap::default(),
        option_scope: None,
        state: GuardedReplacePartTargetState::PatternCandidate,
    });
}

pub(super) fn activate_guarded_replace_part_pattern_target(
    targets: &mut [GuardedReplacePartTarget],
    index: usize,
    bindings: SymbolExprMap,
    option_scope: Option<OptionValueScope>,
) {
    targets[index].bindings = bindings;
    targets[index].option_scope = option_scope;
    targets[index].state = GuardedReplacePartTargetState::PendingGuard;
}

const LINEAR_TARGET_LIMIT: usize = 16;

fn same_path(left: &GuardedReplacePartTarget, right: &GuardedReplacePartTarget) -> bool {
    #[cfg(test)]
    PATH_PROBES.set(PATH_PROBES.get() + 1);
    left.path == right.path
}

/// Keep only the last pending spec per (rule, path). Leave indices intact
/// until matching finishes, since a suspended match can resume mid-range.
/// Return the number of distinct slots emitted, zero for a linear scan.
pub(super) fn deduplicate_pending_targets(
    targets: &mut [GuardedReplacePartTarget],
    mut emit_slot: impl FnMut(usize),
) -> usize {
    use GuardedReplacePartTargetState::PendingGuard;

    if targets.len() <= LINEAR_TARGET_LIMIT {
        for i in 0..targets.len() {
            let target = &targets[i];
            if target.state != PendingGuard {
                continue;
            }
            if targets[i + 1..]
                .iter()
                .take_while(|later| later.rule_index == target.rule_index)
                .any(|later| later.state == PendingGuard && same_path(later, target))
            {
                targets[i].state = GuardedReplacePartTargetState::Inactive;
            }
        }
        return 0;
    }

    // Targets are rule-major. In reverse, the first match per rule wins.
    // Across rules the same path shares a slot emitted in selection order.
    let mut paths = HashMap::new();
    for target in targets.iter_mut().rev() {
        if target.state != PendingGuard {
            continue;
        }
        let next = paths.len();
        #[cfg(test)]
        PATH_PROBES.set(PATH_PROBES.get() + 1);
        let (rule, slot) = paths.entry(target.path.as_slice()).or_insert((None, next));
        if rule.replace(target.rule_index) == Some(target.rule_index) {
            target.state = GuardedReplacePartTargetState::Inactive;
        } else {
            emit_slot(*slot);
        }
    }
    #[cfg(test)]
    MAP_CAPACITY.set(paths.capacity());
    paths.len()
}

/// A slot per surviving target and an acceptance flag per distinct path.
/// Only large cross-rule contests need storage during guard evaluation.
pub(super) type PathClaims = Option<Box<(Vec<usize>, Vec<bool>)>>;

pub(super) fn prepare_guarded_selection(targets: &mut Vec<GuardedReplacePartTarget>) -> PathClaims {
    let mut slots = Vec::new();
    let distinct = deduplicate_pending_targets(targets, |slot| slots.push(slot));
    #[cfg(test)]
    SLOT_CAPACITY.set(slots.capacity());
    targets.retain(|t| t.state == GuardedReplacePartTargetState::PendingGuard);
    if distinct == 0 || distinct == targets.len() {
        return None;
    }
    slots.reverse();
    Some(Box::new((slots, vec![false; distinct])))
}

pub(super) fn path_claimed(
    claims: &PathClaims,
    targets: &[GuardedReplacePartTarget],
    index: usize,
) -> bool {
    if let Some((slots, claimed)) = claims.as_deref() {
        return claimed[slots[index]];
    }
    // A large selection without a table has only distinct paths.
    targets.len() <= LINEAR_TARGET_LIMIT
        && targets[index + 1..].iter().any(|later| {
            later.state == GuardedReplacePartTargetState::Accepted
                && same_path(later, &targets[index])
        })
}

pub(super) fn claim_path(claims: &mut PathClaims, index: usize) {
    if let Some((slots, claimed)) = claims.as_deref_mut() {
        claimed[slots[index]] = true;
    }
}

#[cfg(test)]
thread_local! {
    static PATH_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MAP_CAPACITY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SLOT_CAPACITY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
