//! Runtime-owned retained cursors for saved native fold drivers.
//!
//! A saved registration re-runs an in-tree handler whose live cursor state is
//! a Rust local across guest callbacks. The entry store below gives that
//! state an admission owner: each live cursor occupies one slot whose bytes
//! are counted against the active memory limit exactly once, either through
//! a retention lease (armed) or through the admission walk (unarmed). The
//! driver only ever holds an opaque turn; every byte count is weighed here,
//! from the state's own root trace, never supplied by a caller.
//!
//! Consumers: the drive scope pushes and pops the entry on every exit; the
//! freeze and successor transfers consume it at a real owner boundary; the
//! wake guard consumes wake-origin entries at the wake boundary. An entry is
//! single-counted at every point in that lifecycle.

use super::*;
use crate::runtime::debug_tools::resources::{MemoryOwner, retained_expr_bytes, vm_payload_bytes};
use crate::runtime::expr_helpers::system_expr;
use crate::runtime::suspension::trace::FrameRootTrace;
use crate::runtime::suspension::typed_allocation_bytes;
use crate::runtime::suspension::{SuspensionGeneration, TypedFrame};
use crate::runtime::vm::feedback::Fold;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;

/// Opaque handle to one live retained-cursor entry. A turn never grants
/// access to the state and never carries a byte count; every operation that
/// accepts one re-verifies slot and epoch before acting, so a consumed,
/// replayed or superseded turn is refused rather than mis-attributed.
#[doc(hidden)]
pub struct RetainedCursorTurn {
    slot: usize,
    epoch: u32,
}

#[cfg(test)]
impl RetainedCursorTurn {
    // Forge a stale token for the replay tests without making turns Clone.
    pub(super) fn replay_for_test(&self) -> Self {
        Self {
            slot: self.slot,
            epoch: self.epoch,
        }
    }
}

/// Why a live entry exists. Drive entries are consumed by their scope; wake
/// entries are consumed by the wake guard unless a transfer got there first.
pub(in crate::runtime) enum CursorOrigin {
    Drive,
    Wake(SuspensionGeneration),
}

pub(in crate::runtime) struct CursorEntry {
    /// The exact `vm_payload_bytes` walk of the retained state.
    pub(super) bytes: usize,
    /// Whether the retention lease covers `bytes`; the admission walk counts
    /// the entry only while this is false.
    pub(super) charged: bool,
    pub(super) lease: Option<RetentionLease>,
    pub(super) origin: CursorOrigin,
}

#[derive(Default)]
pub(in crate::runtime) struct CursorSlot {
    /// Bumped whenever a slot is reused by a fresh push, so turns from any
    /// earlier occupant stop matching, including across a wait.
    pub(super) epoch: u32,
    pub(super) entry: Option<CursorEntry>,
}

#[cold]
fn cursor_drift() -> EvalError {
    EvalError::VmError("retained cursor turn is not live".into())
}

#[cold]
fn cursor_accounting_drift() -> EvalError {
    EvalError::VmError("retained cursor byte accounting drifted".into())
}

/// The `Vec::push` history growth bound: the amortized capacity jump for
/// `size_of::<Expr>()`-sized elements (a four-slot minimum, then doubling).
fn history_growth_bound(history: &Vec<Expr>) -> usize {
    if history.capacity() > history.len() {
        return 0;
    }
    let next = history.capacity().saturating_mul(2).max(4);
    next.saturating_sub(history.capacity())
        .saturating_mul(size_of::<Expr>())
}

mod ops;

impl AccountingRoute {
    // Reuse an existing slot on ordinary turns. Cold growth reserves exactly
    // the admitted number of additional slots, including the very first one.
    // A plain resize from empty would allocate four slots and then shrink.
    #[cold]
    fn grow_cursor_store(&mut self, additional: usize) {
        let mut slots = std::mem::take(&mut self.cursors).into_vec();
        slots.reserve_exact(additional);
        slots.resize_with(slots.len() + additional, CursorSlot::default);
        self.cursors = slots.into_boxed_slice();
    }
}

impl Session {
    // --- store helpers ---------------------------------------------------

    fn walk_retained_cursor<R: FrameRootTrace>(state: &R) -> usize {
        vm_payload_bytes(|visitor| state.trace_roots(visitor))
    }

    /// Bytes recorded for a live turn, or `None` when it is stale.
    fn retained_cursor_bytes(&self, turn: &RetainedCursorTurn) -> Option<usize> {
        let slot = self.accounting_route.as_ref()?.cursors.get(turn.slot)?;
        if slot.epoch != turn.epoch {
            return None;
        }
        slot.entry.as_ref().map(|entry| entry.bytes)
    }

    /// Remove the entry a turn points at, if it is still live. Dropping the
    /// entry releases its lease; the store keeps the slot for reuse.
    fn consume_retained_cursor_entry(&mut self, turn: &RetainedCursorTurn) -> Option<CursorEntry> {
        let slot = self.accounting_route.as_mut()?.cursors.get_mut(turn.slot)?;
        if slot.epoch != turn.epoch {
            return None;
        }
        slot.entry.take()
    }

    /// Admit and record a retained state under a fresh turn.
    pub(super) fn begin_retained_cursor<R: FrameRootTrace>(
        &mut self,
        state: &R,
        origin: CursorOrigin,
    ) -> Result<RetainedCursorTurn, EvalError> {
        let bytes = Self::walk_retained_cursor(state);
        // Preflight the new control storage (S) together with the payload
        // (R). A refusal must not grow the store or allocate a first ledger.
        let route = self.accounting_route.as_deref();
        let slots = route.map_or(&[][..], |route| &*route.cursors);
        let vacant = slots
            .iter()
            .position(|slot| slot.entry.is_none() && slot.epoch < u32::MAX);
        let slot_index = vacant.unwrap_or(slots.len());
        let growth = if vacant.is_none() {
            slots.len().max(1)
        } else {
            0
        };
        let armed = self.current_memory_limit.is_some();
        if armed {
            let mut extra = growth.saturating_mul(size_of::<CursorSlot>());
            if route.is_none() {
                extra = extra.saturating_add(size_of::<AccountingRoute>());
            }
            if route.is_none_or(|route| route.retention.is_none()) {
                extra = extra.saturating_add(size_of::<RetentionLedger>() + 2 * size_of::<usize>());
            }
            self.enforce_active_memory_limit_for_projected_bytes(bytes.saturating_add(extra))?;
        }
        let lease = armed.then(|| {
            let mut lease = RetentionLease::new(self);
            lease.resize(Some(bytes));
            lease
        });
        let route = self.accounting_route.get_or_insert_with(Default::default);
        if growth != 0 {
            route.grow_cursor_store(growth);
        }
        let slot = route.cursors.get_mut(slot_index).ok_or_else(cursor_drift)?;
        slot.epoch += 1;
        let epoch = slot.epoch;
        slot.entry = Some(CursorEntry {
            bytes,
            charged: lease.is_some(),
            lease,
            origin,
        });
        self.refresh_memory_owner(MemoryOwner::AccountingRoute);
        Ok(RetainedCursorTurn {
            slot: slot_index,
            epoch,
        })
    }

    /// Update one entry's recorded bytes and lease to the exact post-op walk
    /// delta, in a single edit. A checked underflow or overflow is a
    /// bookkeeping defect and refuses the step instead of guessing.
    fn reconcile_retained_cursor(
        &mut self,
        turn: &RetainedCursorTurn,
        before: usize,
        after: usize,
    ) -> Result<(), EvalError> {
        let route = self.accounting_route.as_mut().ok_or_else(cursor_drift)?;
        let slot = route.cursors.get_mut(turn.slot).ok_or_else(cursor_drift)?;
        if slot.epoch != turn.epoch {
            return Err(cursor_drift());
        }
        let entry = slot.entry.as_mut().ok_or_else(cursor_drift)?;
        let next = if after >= before {
            entry
                .bytes
                .checked_add(after - before)
                .ok_or_else(cursor_accounting_drift)?
        } else {
            entry
                .bytes
                .checked_sub(before - after)
                .ok_or_else(cursor_accounting_drift)?
        };
        entry.bytes = next;
        if let Some(lease) = &mut entry.lease {
            lease.resize(Some(next));
        }
        Ok(())
    }

    // --- regime flips ----------------------------------------------------

    /// Charge every live cursor entry into the retention ledger on arming.
    /// Byte-neutral for admission: each entry leaves the walk term as its
    /// lease enters the ledger. A disarm leaves the leases in place, which
    /// is equally single-counted while armed; re-arming is then a no-op here.
    pub(in crate::runtime) fn charge_retained_cursor_entries_on_arm(&mut self) {
        if self.current_memory_limit.is_none() {
            return;
        }
        // Creating a lease refreshes the route but does not move its slots.
        // Walk by index so arming needs no temporary list of live entries.
        let Some(route) = self.accounting_route.as_ref() else {
            return;
        };
        for index in 0..route.cursors.len() {
            let Some(bytes) = self
                .accounting_route
                .as_ref()
                .and_then(|route| route.cursors.get(index))
                .and_then(|slot| slot.entry.as_ref())
                .filter(|entry| !entry.charged)
                .map(|entry| entry.bytes)
            else {
                continue;
            };
            let mut lease = RetentionLease::new(self);
            lease.resize(Some(bytes));
            let Some(entry) = self
                .accounting_route
                .as_mut()
                .and_then(|route| route.cursors.get_mut(index))
                .and_then(|slot| slot.entry.as_mut())
            else {
                continue;
            };
            if !entry.charged {
                entry.lease = Some(lease);
                entry.charged = true;
            }
        }
    }

    /// Consume the retained-cursor entries this wake boundary created.
    /// A freeze or successor transfer inside the boundary has already
    /// consumed the entry it owned; a completed or failed resumed body has
    /// not. Entries from any other wake are left for the test-build observer
    /// to detect as leaks. Production performs the removal only.
    pub(in crate::runtime) fn consume_wake_origin_cursor_entries(
        &mut self,
        wake: SuspensionGeneration,
    ) {
        let Some(route) = self.accounting_route.as_mut() else {
            return;
        };
        for slot in &mut route.cursors {
            if matches!(
                slot.entry.as_ref().map(|entry| &entry.origin),
                Some(CursorOrigin::Wake(origin)) if *origin == wake
            ) {
                slot.entry = None;
            }
        }
    }

    // --- test-only observers ---------------------------------------------

    /// Number of live retained-cursor entries, by origin class.
    #[doc(hidden)]
    pub fn retained_cursor_live_entries(&self) -> (usize, usize) {
        let mut drive = 0;
        let mut wake = 0;
        if let Some(route) = self.accounting_route.as_ref() {
            for slot in &route.cursors {
                match slot.entry.as_ref().map(|entry| &entry.origin) {
                    Some(CursorOrigin::Drive) => drive += 1,
                    Some(CursorOrigin::Wake(_)) => wake += 1,
                    None => (),
                }
            }
        }
        (drive, wake)
    }

    /// The walk-admission bytes of live uncharged entries (armed entries are
    /// lease-covered and excluded), matching `retained_admission_bytes`.
    #[doc(hidden)]
    pub fn retained_cursor_walk_admission_bytes(&self) -> usize {
        self.accounting_route
            .as_ref()
            .map(|route| {
                route
                    .cursors
                    .iter()
                    .filter_map(|slot| slot.entry.as_ref())
                    .filter(|entry| !entry.charged)
                    .map(|entry| entry.bytes)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// The lease-held bytes of live charged entries: the entry-attributable
    /// contribution to the retention ledger.
    #[doc(hidden)]
    pub fn retained_cursor_charged_bytes(&self) -> usize {
        self.accounting_route
            .as_ref()
            .map(|route| {
                route
                    .cursors
                    .iter()
                    .filter_map(|slot| slot.entry.as_ref())
                    .filter(|entry| entry.charged)
                    .map(|entry| entry.bytes)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// The lease-discipline check scoped to the entry-attributable
    /// contribution: every charged entry holds a lease of exactly its bytes,
    /// and no entry is charged without one.
    #[doc(hidden)]
    pub fn retained_cursor_discipline(&self) -> Result<(), &'static str> {
        let Some(route) = self.accounting_route.as_ref() else {
            return Ok(());
        };
        for slot in &route.cursors {
            let Some(entry) = slot.entry.as_ref() else {
                continue;
            };
            match (&entry.lease, entry.charged) {
                (Some(lease), true) => {
                    if lease.admitted_bytes() != Some(entry.bytes) {
                        return Err("charged entry lease does not match its bytes");
                    }
                }
                (None, false) => (),
                (Some(_), false) => return Err("uncharged entry holds a lease"),
                (None, true) => return Err("charged entry holds no lease"),
            }
        }
        Ok(())
    }
}
