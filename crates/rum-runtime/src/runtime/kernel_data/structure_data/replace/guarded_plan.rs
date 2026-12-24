use super::positions::{Positions, Walker};
use super::*;
use std::collections::HashMap;

pub(super) fn append_replace_part_targets(
    session: &Session,
    expr: &Expr,
    positions: Positions<'_>,
    rule_index: usize,
    state: GuardedReplacePartTargetState,
    targets: &mut Vec<GuardedReplacePartTarget>,
) -> Result<std::ops::Range<usize>, EvalError> {
    Walker::new(session).collect(expr, None, positions, targets, |_, path| {
        Ok(GuardedReplacePartTarget {
            path,
            rule_index,
            bindings: SymbolExprMap::default(),
            option_scope: None,
            state,
        })
    })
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
