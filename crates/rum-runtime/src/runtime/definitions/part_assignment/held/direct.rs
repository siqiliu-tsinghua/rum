//! A current stability proof implies flat rules with distinct keys. Use
//! the lookup index when present, and let the immediate Part writer maintain it.
//! No proof, index or mutable borrow crosses the update or an input wait.
use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;

fn wide<'a>(root: &'a Expr, steps: &[Expr]) -> Option<&'a SharedArgs> {
    let Expr::Call { head, args } = root else {
        return None;
    };
    (steps.len() == 1
        && args.len() > ASSOCIATION_INDEX_THRESHOLD
        && is_system_symbol_name(head, "Association"))
    .then_some(args)
}

pub(super) fn read(
    s: &mut Session,
    owner: &Symbol,
    steps: &[Expr],
) -> Result<Option<(Expr, bool)>, Failure> {
    if steps.len() != 1 || s.current_memory_limit.is_some() {
        return Ok(None);
    }
    let Some(args) = s.part_owner_value(owner).and_then(|root| wide(root, steps)) else {
        return Ok(None);
    };
    if !s.association_lvalue_has_valid_direct_proof(owner) {
        return Ok(None);
    }
    let args = args.clone();
    let position = if let Some(key) = plan::selector_key(&steps[0]) {
        // Do not recursively hash a compound selector. The canonical
        // planner uses a bounded structural prefix for such keys.
        if matches!(key, Expr::Call { .. }) {
            return Ok(None);
        }
        let probe = s.association_lookup_cache.probe(&args, key);
        s.refresh_memory_owner(MemoryOwner::AssociationLookupCache);
        let slot = if let AssociationLookupCacheProbe::Indexed(index) = probe {
            index
        } else {
            let mut found = None;
            for (i, rule) in args.iter().enumerate() {
                if i % POLL_STRIDE == 0 {
                    s.poll_vm_wake()?;
                }
                if flat_association_rule_parts(rule).is_some_and(|(k, _)| k == key) {
                    found = Some(i);
                    break;
                }
            }
            found
        };
        slot.ok_or_else(|| Failure::Missing(key.clone()))?
    } else {
        let Some(slot) = expr_as_signed_isize(&steps[0])
            .and_then(|n| normalize_structural_arg_position(n, args.len()))
        else {
            return Ok(None);
        };
        slot
    };
    let rule = &args[position];
    let Some((_, value)) = flat_association_rule_parts(rule) else {
        return Ok(None);
    };
    let delayed = matches!(rule, Expr::Call{head,..} if is_system_symbol_name(head, "RuleDelayed"));
    Ok(Some((Budget::new(s).copy(value)?, delayed)))
}

impl HeldPart {
    pub(super) fn direct_key(&self, s: &Session) -> Option<Expr> {
        let old = wide(&self.root, &self.selectors)?;
        let Expr::Call { head, args } = s.part_owner_value(&self.owner)? else {
            return None;
        };
        if !SharedArgs::ptr_eq(old, args)
            || !is_system_symbol_name(head, "Association")
            || s.current_memory_limit.is_some()
            || s.resource_limits.generated_element_limit < args.len().saturating_add(3)
        {
            return None;
        }
        if !s.association_lvalue_has_valid_direct_proof(&self.owner) {
            return None;
        }
        let selector = &self.selectors[0];
        let key = if let Some(key) = plan::selector_key(selector) {
            key
        } else {
            let slot =
                normalize_structural_arg_position(expr_as_signed_isize(selector)?, args.len())?;
            flat_association_rule_parts(&args[slot])?.0
        };
        matches!(key, Expr::Atom(_)).then(|| key.clone())
    }
}
