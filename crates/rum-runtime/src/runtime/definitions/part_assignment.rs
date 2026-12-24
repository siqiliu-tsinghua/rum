mod association;
mod direct_list;
mod held;
pub(super) use held::HeldPart;
mod plan;
mod rebuild;
mod resume_frames;

use super::super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::kernel_data::rebuild_budget::Budget;
use crate::runtime::native_stack_guard::run_with_native_stack_guard;

const POLL_STRIDE: usize = 256;

/// Only syntax and the admission decision survive callbacks. The original
/// value and any proof of its shape must never authorize a subsequent store.
#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct AssociationPartAdmission {
    named: bool,
    direct_key: bool,
}

#[cfg(test)]
use std::cell::RefCell;

impl Session {
    pub(in crate::runtime) fn try_set_positional_part_lvalue(
        &mut self,
        lhs: Expr,
        rhs: Expr,
    ) -> Result<Option<Expr>, EvalError> {
        let Expr::Call { head, args } = &lhs else {
            return Ok(None);
        };
        if !is_system_symbol_name(head, "Part") {
            return Ok(None);
        }

        let Some((owner, selectors)) = args.split_first() else {
            self.push_positional_part_assignment_argform(
                "expected Part assignment to have a symbol owner and at least one selector",
            );
            return Ok(Some(rhs));
        };
        let Some(owner) = expr_as_symbol(owner).copied() else {
            self.push_positional_part_assignment_argform(format!(
                "expected Part assignment owner to be a symbol, got {owner}",
            ));
            return Ok(Some(rhs));
        };
        if selectors.is_empty() {
            self.push_positional_part_assignment_argform(
                "expected Part assignment to have at least one selector",
            );
            return Ok(Some(rhs));
        }

        let evaluated_result = self.evaluate_part_selectors_owned(selectors.to_vec());
        let witness = slot_witness(&evaluated_result);
        let evaluated_selectors = match evaluated_result {
            Ok(evaluated_selectors) => evaluated_selectors,
            Err(EvalError::InputRequired { request }) => {
                return resume_frames::suspend_positional_part_selectors(
                    self, owner, rhs, witness, request,
                )
                .map(Some);
            }
            Err(error) => return Err(error),
        };
        self.finish_part_assignment(owner, None, evaluated_selectors, rhs)
            .map(Some)
    }

    pub(in crate::runtime) fn admit_association_part(
        &self,
        owner: &Symbol,
        named: bool,
        selectors: &[Expr],
    ) -> Result<Option<AssociationPartAdmission>, EvalError> {
        let direct_key = plan::single_explicit_key(selectors).is_some();
        if !(direct_key && self.association_lvalue_has_valid_direct_proof(owner))
            && self.association_lvalue_current(owner)?.is_none()
        {
            return Ok(None);
        }
        Ok(Some(AssociationPartAdmission { named, direct_key }))
    }

    /// Part and function-call admission both need a valid Association.
    /// Inspect the rule syntax without cloning or canonicalizing its values.
    pub(in crate::runtime) fn association_lvalue_current(
        &self,
        owner: &Symbol,
    ) -> Result<Option<&Expr>, EvalError> {
        let Some(value @ Expr::Call { head, args }) = self.part_owner_value(owner) else {
            return Ok(None);
        };
        Ok((is_system_symbol_name(head, "Association")
            && plan::Entry::valid(&mut Budget::new(self), args)?)
        .then_some(value))
    }

    fn part_owner_value(&self, owner: &Symbol) -> Option<&Expr> {
        self.definitions.get(owner)?.own_value.as_ref()
    }

    pub(in crate::runtime) fn finish_part_assignment(
        &mut self,
        owner: Symbol,
        admission: Option<AssociationPartAdmission>,
        selectors: EvaluatedPartSelectors,
        rhs: Expr,
    ) -> Result<Expr, EvalError> {
        if !self.ensure_symbol_not_protected_for_write("Set", &owner) {
            return Ok(rhs);
        }
        if self.removed_symbols.contains(&owner) {
            self.push_positional_part_assignment_argform(format!(
                "Part assignment owner {owner} has been removed"
            ));
            return Ok(rhs);
        }
        if selectors.as_slice().is_empty() {
            self.push_positional_part_assignment_argform(
                "expected Part assignment to have at least one selector",
            );
            return Ok(rhs);
        }
        let named = admission.is_some_and(|a| a.named);
        if !named
            && matches!(self.part_owner_value(&owner), Some(Expr::Call {head,..}) if is_system_symbol_name(head, heads::structure::LIST))
        {
            if self.try_direct_list_selectors(&owner, selectors.as_slice(), &rhs)? {
                return Ok(rhs);
            }
        } else if admission.is_some_and(|a| a.direct_key) && self.current_memory_limit.is_none() {
            if let Some(key) = plan::single_explicit_key(selectors.as_slice()) {
                if self.try_direct_association_rule_update(&owner, key.clone(), &rhs)? {
                    self.installed_system_own_values.remove(&owner);
                    return Ok(rhs);
                }
            }
        }

        // Plan and rebuild borrow the latest value. No evaluator or observer
        // can run between this read and the single definition replacement.
        let result: Result<_, plan::Failure> = run_with_native_stack_guard(self, |depth| {
            let root = self.part_owner_value(&owner).ok_or(plan::Failure::Owner)?;
            let mut budget = Budget::new(self);
            let plan = plan::resolve(&mut budget, root, admission, selectors.as_slice(), depth)?;
            Ok(plan.apply(&mut budget, &rhs)?)
        })?;
        let write = match result {
            Ok(write) => write,
            Err(failure) => {
                failure.report(self, &owner, admission, &selectors)?;
                return Ok(rhs);
            }
        };

        self.poll_vm_wake()?;
        if take_positional_part_assignment_failure(&owner) {
            return Err(EvalError::Cancelled);
        }
        self.installed_system_own_values.remove(&owner);
        let definition = self.definitions.entry(owner).or_default();
        definition.own_value = Some(write.value);
        definition.delayed_own_value = None;
        self.bump_evaluation_epoch_for_symbol(&owner);
        Ok(rhs)
    }

    #[cfg(test)]
    pub(in crate::runtime) fn fail_next_positional_part_assignment_after_slot_replacement(
        &mut self,
        target: Symbol,
    ) {
        POSITIONAL_PART_ASSIGNMENT_FAILURE_TARGET.with(|pending| {
            *pending.borrow_mut() = Some(target);
        });
    }

    fn push_positional_part_assignment_argform(&mut self, detail: impl Into<String>) {
        self.push_message("Set", "argform", detail);
    }
}

#[cfg(test)]
thread_local! {
    static POSITIONAL_PART_ASSIGNMENT_FAILURE_TARGET: RefCell<Option<Symbol>> = const {
        RefCell::new(None)
    };
}

#[cfg(test)]
fn take_positional_part_assignment_failure(target: &Symbol) -> bool {
    POSITIONAL_PART_ASSIGNMENT_FAILURE_TARGET.with(|pending| {
        let mut pending = pending.borrow_mut();
        if pending
            .as_ref()
            .is_some_and(|candidate| candidate == target)
        {
            pending.take();
            true
        } else {
            false
        }
    })
}

#[cfg(not(test))]
#[inline]
fn take_positional_part_assignment_failure(_target: &Symbol) -> bool {
    false
}

pub(in crate::runtime) use association::canonical_association_rules;
