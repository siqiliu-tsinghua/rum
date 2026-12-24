//! The proven in-place route is confined to positive List spines.
use super::*;
use crate::runtime::definitions::incremental_mutation::DefinitionValueRollback;

impl Session {
    pub(super) fn try_direct_list_selectors(
        &mut self,
        target: &Symbol,
        selectors: &[Expr],
        rhs: &Expr,
    ) -> Result<bool, EvalError> {
        // Declining here is not a diagnostic. A later component may name
        // an Association value below a positive List prefix.
        if let [only] = selectors {
            return match expr_as_signed_isize(only) {
                Some(n) if n > 0 => self.try_direct_positional_part_assignment(target, &[n], rhs),
                _ => Ok(false),
            };
        }
        if self.current_memory_limit.is_some()
            || (self.interrupt_armed && selectors.len() > POLL_STRIDE)
        {
            return Ok(false);
        }
        let path = selectors
            .iter()
            .map(|s| expr_as_signed_isize(s).filter(|n| *n > 0))
            .collect::<Option<Vec<_>>>();
        match path {
            Some(path) => self.try_direct_positional_part_assignment(target, &path, rhs),
            None => Ok(false),
        }
    }

    pub(in crate::runtime) fn try_direct_positional_part_assignment(
        &mut self,
        target: &Symbol,
        path: &[isize],
        rhs: &Expr,
    ) -> Result<bool, EvalError> {
        if !self.direct_part_assignment_environment_is_unobservable(target) {
            return Ok(false);
        }

        let Some(plan) = self.direct_positional_part_assignment_plan(target, path) else {
            return Ok(false);
        };

        if self.interrupt_armed {
            self.poll_vm_wake()?;
        }
        if !self.ensure_symbol_not_protected_for_write("Set", target) {
            return Ok(true);
        }
        if self.removed_symbols.contains(target)
            || !self.direct_positional_part_assignment_plan_still_matches(target, &plan)
            || !self.direct_positional_part_assignment_cache_entries_are_evictable(&plan)
        {
            return Ok(false);
        }

        self.evict_call_stability_keys(&plan.cache_keys);
        let replacement = rhs.clone();
        {
            let Some(definition) = self.definitions.get_mut(target) else {
                return Ok(false);
            };
            let Some(mut value_guard) = DefinitionValueRollback::take(&mut definition.own_value)
            else {
                return Ok(false);
            };
            if !direct_positional_part_assignment_value_matches_plan(value_guard.value_mut(), &plan)
            {
                return Ok(false);
            }
            let Some(slot) =
                exact_plain_list_part_assignment_slot_mut(value_guard.value_mut(), &plan.path)
            else {
                return Ok(false);
            };

            let slot_guard = PartAssignmentSlotRollback::replace(slot, replacement);
            if take_positional_part_assignment_failure(target) {
                return Err(EvalError::Cancelled);
            }
            slot_guard.commit();
            value_guard.commit();
            definition.delayed_own_value = None;
        }

        self.installed_system_own_values.remove(target);
        self.bump_evaluation_epoch_for_symbol(target);
        Ok(true)
    }

    fn direct_positional_part_assignment_plan(
        &self,
        target: &Symbol,
        path: &[isize],
    ) -> Option<DirectPositionalPartAssignmentPlan> {
        let current = self
            .definitions
            .get(target)
            .and_then(|definition| definition.own_value.as_ref())?;
        direct_positional_part_assignment_plan(current, path)
    }

    fn direct_positional_part_assignment_plan_still_matches(
        &self,
        target: &Symbol,
        plan: &DirectPositionalPartAssignmentPlan,
    ) -> bool {
        self.definitions
            .get(target)
            .and_then(|definition| definition.own_value.as_ref())
            .is_some_and(|current| {
                direct_positional_part_assignment_value_matches_plan(current, plan)
            })
    }

    fn direct_positional_part_assignment_cache_entries_are_evictable(
        &self,
        plan: &DirectPositionalPartAssignmentPlan,
    ) -> bool {
        plan.cache_keys.iter().all(|key| {
            self.call_stability_cache
                .get(key)
                .is_none_or(|entry| CallStabilityCacheKey::new(&entry.head, &entry.args) == *key)
        })
    }
}

struct DirectPositionalPartAssignmentPlan {
    path: Vec<usize>,
    cache_keys: Vec<CallStabilityCacheKey>,
}

fn direct_positional_part_assignment_plan(
    root: &Expr,
    path: &[isize],
) -> Option<DirectPositionalPartAssignmentPlan> {
    if path.is_empty() {
        return None;
    }

    let mut selected = root;
    let mut normalized_path = Vec::with_capacity(path.len());
    let mut cache_keys = Vec::with_capacity(path.len());
    for &component in path {
        let Expr::Call { head, args } = selected else {
            return None;
        };
        if !is_system_symbol_name(head, heads::structure::LIST) {
            return None;
        }
        let index = usize::try_from(component.checked_sub(1)?).ok()?;
        selected = args.get(index)?;
        normalized_path.push(index);
        cache_keys.push(CallStabilityCacheKey::new(head, args));
    }

    Some(DirectPositionalPartAssignmentPlan {
        path: normalized_path,
        cache_keys,
    })
}

// Inline the two plan checks so each caller can reuse the path and cache
// key lengths it already holds during a positional write.
#[inline(always)]
fn direct_positional_part_assignment_value_matches_plan(
    root: &Expr,
    plan: &DirectPositionalPartAssignmentPlan,
) -> bool {
    if plan.path.len() != plan.cache_keys.len() || plan.path.is_empty() {
        return false;
    }

    let mut selected = root;
    for (&index, &cache_key) in plan.path.iter().zip(&plan.cache_keys) {
        let Expr::Call { head, args } = selected else {
            return false;
        };
        if !is_system_symbol_name(head, heads::structure::LIST)
            || CallStabilityCacheKey::new(head, args) != cache_key
        {
            return false;
        }
        let Some(child) = args.get(index) else {
            return false;
        };
        selected = child;
    }

    true
}

fn exact_plain_list_part_assignment_slot_mut<'a>(
    root: &'a mut Expr,
    path: &[usize],
) -> Option<&'a mut Expr> {
    let mut selected = root;
    for (depth, &index) in path.iter().enumerate() {
        let Expr::Call { head, args } = selected else {
            return None;
        };
        if !is_system_symbol_name(head, heads::structure::LIST) {
            return None;
        }
        // Mutate only an already unique spine. If an alias survives proof
        // eviction, the checked rebuild copies it in interruptible chunks.
        let child = args.get_mut()?.get_mut(index)?;
        if depth + 1 == path.len() {
            return Some(child);
        }
        selected = child;
    }

    None
}

struct PartAssignmentSlotRollback<'a> {
    slot: &'a mut Expr,
    previous: Expr,
    committed: bool,
}

impl<'a> PartAssignmentSlotRollback<'a> {
    fn replace(slot: &'a mut Expr, replacement: Expr) -> Self {
        let previous = std::mem::replace(slot, replacement);
        Self {
            slot,
            previous,
            committed: false,
        }
    }

    fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for PartAssignmentSlotRollback<'_> {
    fn drop(&mut self) {
        if !self.committed {
            std::mem::swap(self.slot, &mut self.previous);
        }
    }
}
