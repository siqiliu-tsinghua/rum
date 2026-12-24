//! A held update reads and writes the same post-selector snapshot. Keep
//! only evaluated selectors across guest work. A store walks that immutable
//! data again, without evaluating a key, selector or delayed rule.
mod direct;
mod groups;
mod selectors;

use super::*;
use plan::{Failure, Plan};

#[derive(Clone, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime::definitions) struct HeldPart {
    owner: Symbol,
    root: Expr,
    selectors: SharedArgs,
    pub(in crate::runtime::definitions) refusal: Expr,
    pub(in crate::runtime::definitions) delayed: bool,
}

impl Session {
    pub(in crate::runtime::definitions) fn held_association_path(
        &self,
        root: Option<&Expr>,
        selectors: &[Expr],
    ) -> Result<bool, EvalError> {
        // Minimal kernels without a Key builtin retain the generic
        // unsupported-call path (including an unresolved bare Key[x]).
        if matches!(selectors, [Expr::Call {head,..}]
            if expr_as_symbol(head).is_some_and(|name| !name.is_system()))
            && !self.builtins.contains_key(&Symbol::system("Key"))
        {
            return Ok(false);
        }
        if let [selector] = selectors {
            return Ok(root.is_some_and(has_association_head) || selectors::keyed(selector));
        }
        let Some(root) = root else {
            return Ok(selectors.iter().any(selectors::keyed));
        };
        if selectors::reaches_association(&mut Budget::new(self), root, selectors)? {
            return Ok(true);
        }
        // A key still requires an Association if a callback has changed
        // or removed the container before the first read.
        Ok(selectors.iter().any(selectors::keyed))
    }

    #[inline(never)]
    pub(in crate::runtime::definitions) fn prepare_held_association(
        &mut self,
        owner: Symbol,
        selectors: &EvaluatedPartSelectors,
        rhs: Option<&Expr>,
    ) -> Result<Result<(HeldPart, Expr), Expr>, EvalError> {
        if !self.held_association_writable(&owner) {
            return Ok(Err(refusal(self, rhs, None)?));
        }
        let steps = selectors.as_slice();
        // A standalone call outside the selector grammar has its own
        // established Part/Set diagnostic. A shadowed Key is never a key.
        if let [offender @ Expr::Call { head, .. }] = steps {
            if expr_as_symbol(head).is_some_and(|name| !name.is_system() && name.name() != "Key") {
                self.push_invalid_part_target_selector_messages(offender);
                return Ok(Err(refusal(self, rhs, None)?));
            }
        }
        let admission = Some(AssociationPartAdmission {
            named: false,
            direct_key: false,
        });
        let direct = direct::read(self, &owner, steps);
        let result = run_with_native_stack_guard(self, |depth| {
            let direct = direct?;
            let mut budget = Budget::new(self);
            let root = self.part_owner_value(&owner).ok_or(Failure::Owner)?;
            let (current, delayed) = if steps.iter().any(selectors::grouped) {
                groups::select(&mut budget, root, steps, depth)?
            } else if let Some(value) = direct {
                value
            } else {
                plan::resolve(&mut budget, root, admission, steps, depth)?.read(&mut budget)?
            };
            let mut saved = budget.arguments(steps.len())?;
            for (i, step) in steps.iter().enumerate() {
                if i % POLL_STRIDE == 0 {
                    budget.poll()?;
                }
                saved.push(budget.copy(step)?);
            }
            let target = HeldPart {
                owner,
                root: budget.copy(root)?,
                selectors: SharedArgs::new(saved),
                refusal: match rhs {
                    Some(value) => budget.copy(value)?,
                    None => system_expr("$Failed"),
                },
                delayed,
            };
            Ok::<_, Failure>((target, current))
        })?;
        match result {
            Ok(pair) => Ok(Ok(pair)),
            Err(failure) => {
                if let Failure::Stop(error) = failure {
                    return Err(error);
                }
                let value = refusal(self, rhs, Some(&failure))?;
                failure.report(self, &owner, admission, selectors)?;
                Ok(Err(value))
            }
        }
    }

    fn held_association_writable(&mut self, owner: &Symbol) -> bool {
        if !self.ensure_symbol_not_protected_for_write("Set", owner) {
            return false;
        }
        if self.removed_symbols.contains(owner) {
            self.push_positional_part_assignment_argform(format!(
                "Part assignment owner {owner} has been removed"
            ));
            return false;
        }
        if self.part_owner_value(owner).is_none() {
            self.push_positional_part_assignment_argform(format!(
                "expected Part assignment owner {owner} to have a current List or Association value"
            ));
            return false;
        }
        true
    }
}

fn refusal(s: &Session, rhs: Option<&Expr>, failure: Option<&Failure>) -> Result<Expr, EvalError> {
    let mut budget = Budget::new(s);
    if let Some(value) = rhs {
        return budget.copy(value);
    }
    let Some(Failure::Missing(key)) = failure else {
        return Ok(system_expr("$Failed"));
    };
    // Preserve the read-side Missing["KeyAbsent", Key[...]] for unary
    // updates, which have no right-hand side to return.
    budget.head()?;
    let mut key_args = budget.arguments(1)?;
    key_args.push(budget.copy(key)?);
    budget.head()?;
    let mut args = budget.arguments(2)?;
    let tag = Atom::String("KeyAbsent".into());
    budget.atom(&tag)?;
    args.push(Expr::Atom(tag));
    args.push(Expr::call(system_expr("Key"), key_args));
    Ok(Expr::call(system_expr("Missing"), args))
}

impl Plan<'_> {
    fn read(self, budget: &mut Budget<'_>) -> Result<(Expr, bool), Failure> {
        let step = self.0.last().ok_or(Failure::Owner)?;
        if let Some((entries, key)) = &step.rules {
            // Set may append here. Read-modify-write always needs an old value.
            let old = entries
                .get(step.slot)
                .ok_or_else(|| Failure::Missing((*key).clone()))?;
            return Ok((budget.copy(old.value)?, old.delayed));
        }
        Ok((budget.copy(&step.args[step.slot])?, false))
    }
}

impl HeldPart {
    pub(in crate::runtime::definitions) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        // FrameRootTrace already visits the occupied expression slots.
        v.visit_vm_capacity(1, 2 * size_of::<usize>() + size_of::<Vec<Expr>>());
        v.visit_vm_capacity(
            self.selectors.capacity() - self.selectors.len(),
            size_of::<Expr>(),
        );
    }

    pub(in crate::runtime::definitions) fn store(
        mut self,
        s: &mut Session,
        updated: &Expr,
    ) -> Result<Option<Expr>, EvalError> {
        if !s.held_association_writable(&self.owner) {
            return Ok(Some(self.refusal));
        }
        if let Some(key) = self.direct_key(s) {
            // The unchanged owner holds the identical backing allocation.
            // Release the snapshot for the writer's uniqueness check. A miss
            // leaves the definition unchanged and runs no guest code.
            drop(self.root);
            if s.try_direct_association_rule_update(&self.owner, key, updated)? {
                s.installed_system_own_values.remove(&self.owner);
                return Ok(None);
            }
            self.root = s
                .part_owner_value(&self.owner)
                .ok_or_else(|| EvalError::VmError("missing held Part snapshot".into()))?
                .clone();
        }
        let steps = self.selectors.as_slice();
        let result = run_with_native_stack_guard(s, |depth| {
            let mut budget = Budget::new(s);
            if steps.iter().any(selectors::grouped) {
                return groups::rebuild(&mut budget, &self.root, steps, depth, updated);
            }
            let plan = plan::resolve(&mut budget, &self.root, None, steps, depth)?;
            Ok(Some(plan.apply(&mut budget, updated)?))
        })?;
        let write = match result {
            Ok(Some(write)) => write,
            Ok(None) => return Ok(None),
            Err(Failure::Stop(error)) => return Err(error),
            Err(_) => {
                return Err(EvalError::VmError(
                    "validated held Part path changed".into(),
                ));
            }
        };
        // Keep the guards in write alive while both the captured snapshot
        // and the owner's old definition are released, even on cancellation.
        drop(self.root);
        Budget::new(s).poll()?;
        s.installed_system_own_values.remove(&self.owner);
        let definition = s.definitions.entry(self.owner).or_default();
        definition.own_value = Some(write.value);
        definition.delayed_own_value = None;
        s.bump_evaluation_epoch_for_symbol(&self.owner);
        Ok(None)
    }

    pub(in crate::runtime::definitions) fn evaluated_target(&self) -> Expr {
        let args = std::iter::once(Expr::Atom(Atom::Symbol(self.owner)))
            .chain(self.selectors.iter().cloned())
            .collect();
        Expr::call(system_expr("Part"), args)
    }
}
