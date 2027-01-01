//! Armed-only planning and admission for the restricted Extract pilot: an
//! ordinary List source, exactly two arguments, and one-component strictly
//! positive integer positions. Every other shape stays a pending case and
//! keeps the original algorithm. The unarmed instantiation of the shared
//! body never reaches this module. See docs/dev/incremental-declarations.md.
// The original generic handler keeps these pilot definitions, but only
// its ordinary instantiation is used. The fresh Build and test companion
// enter the separate, pre-admitted implementation below.
mod selected;

use super::*;
use crate::runtime::debug_tools::resources::retained_expr_bytes;
use std::mem::size_of;

pub(super) enum Plan {
    Restricted { selections: usize },
    Pending,
    FirstInvalid { at: usize },
}

pub(super) fn plan_restricted_positions(
    args: &SharedArgs,
    position_spec: &ExtractPositionSpec,
) -> Plan {
    let [source, _] = args.as_ref() else {
        return Plan::Pending;
    };
    let Expr::Call {
        head,
        args: source_args,
    } = source
    else {
        return Plan::Pending;
    };
    if !is_system_symbol_name(head, heads::structure::LIST) {
        return Plan::Pending;
    }
    for selectors in &position_spec.position_specs {
        if restricted_position(selectors).is_none() {
            return Plan::Pending;
        }
    }
    for (at, selectors) in position_spec.position_specs.iter().enumerate() {
        if restricted_child(source_args, selectors).is_none() {
            return Plan::FirstInvalid { at };
        }
    }
    Plan::Restricted {
        selections: position_spec.position_specs.len(),
    }
}

fn restricted_position(selectors: &[PartSelector]) -> Option<isize> {
    let [PartSelector::Single(AtomicPartSpec::Index(index))] = selectors else {
        return None;
    };
    (*index >= 1).then_some(*index)
}

fn restricted_child<'a>(source_args: &'a [Expr], selectors: &[PartSelector]) -> Option<&'a Expr> {
    let position = restricted_position(selectors)?;
    source_args.get(usize::try_from(position - 1).ok()?)
}

/// Running admission state for one restricted invocation. `occupied` counts
/// the source-child weight of every admitted item. A materialized clone never
/// outweighs its child, so this stays a valid upper bound without rewalking
/// the prefix on every push.
pub(super) struct Prefix {
    selections: usize,
    pub(super) occupied: usize,
}

impl Prefix {
    pub(super) fn new(selections: usize) -> Self {
        Self {
            selections,
            occupied: 0,
        }
    }
}

pub(super) fn admit_restricted_reserve(
    session: &mut Session,
    selections: usize,
) -> Result<(), EvalError> {
    let slots = selections
        .checked_mul(size_of::<Expr>())
        .ok_or_else(|| unrepresentable(session))?;
    session.enforce_active_memory_limit_for_projected_bytes(slots)
}

pub(super) fn admit_restricted_selection(
    session: &mut Session,
    source: &Expr,
    selectors: &[PartSelector],
    prefix: &mut Prefix,
    len: usize,
) -> Result<usize, EvalError> {
    let Expr::Call {
        args: source_args, ..
    } = source
    else {
        return Err(plan_mismatch());
    };
    let Some(child) = restricted_child(source_args, selectors) else {
        // Planning validated this selector list against this source; a miss
        // here is an inconsistent plan, so refuse instead of materializing.
        return Err(plan_mismatch());
    };
    let weight = retained_expr_bytes(child);
    let Some(offered) = restricted_peak(prefix, len, weight) else {
        return Err(unrepresentable(session));
    };
    session.enforce_active_memory_limit_for_projected_bytes(offered)?;
    Ok(weight)
}

fn restricted_peak(prefix: &Prefix, len: usize, weight: usize) -> Option<usize> {
    let spare = prefix
        .selections
        .checked_sub(len)?
        .checked_mul(size_of::<Expr>())?;
    let vector = prefix.occupied.checked_add(spare)?;
    // Both live copies of the original path: the occurrence retained for the
    // push and the transient the missing-key scan clones from the source.
    vector.checked_add(weight)?.checked_add(weight)
}

pub(super) fn admit_restricted_publication(
    session: &mut Session,
    prefix: &Prefix,
    len: usize,
) -> Result<(), EvalError> {
    let head = system_expr(heads::structure::LIST);
    let projected = prefix
        .selections
        .checked_sub(len)
        .and_then(|slots| slots.checked_mul(size_of::<Expr>()))
        .and_then(|spare| prefix.occupied.checked_add(spare))
        .and_then(|vector| vector.checked_add(size_of::<Expr>()))
        .and_then(|vector| vector.checked_add(retained_expr_bytes(&head)))
        .ok_or_else(|| unrepresentable(session))?;
    session.enforce_active_memory_limit_for_projected_bytes(projected)
}

fn unrepresentable(session: &Session) -> EvalError {
    EvalError::MemoryConstraintExceeded {
        limit: session.active_memory_limit().unwrap_or(usize::MAX),
    }
}

/// The allocator granted more capacity than the admitted request covered.
/// The grant is good for the requested slots only, so the excess vector is
/// disposed with its prefix and the interval is refused.
pub(super) fn refuse_capacity_excess(session: &Session) -> EvalError {
    EvalError::MemoryConstraintExceeded {
        limit: session.active_memory_limit().unwrap_or(usize::MAX),
    }
}

fn plan_mismatch() -> EvalError {
    EvalError::VmError("restricted extract plan mismatch".to_owned())
}
