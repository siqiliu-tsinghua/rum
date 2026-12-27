//! One monotonic clock and two views of the same byte ceiling. The session
//! proxy counts repeated spellings, but omits scratch, matchers and shallow
//! signatures. Bound the import's allocations independently, and include
//! retained rebuild storage when checking the session proxy.

use super::{Result, Session};
use crate::runtime::native_stack_guard::snapshot_stack_headroom;
use std::cell::Cell;
mod deadline;
mod rebuild;
pub(super) use deadline::{Deadline, Phase};

const MAX_STAGED: usize = 128 * 1024 * 1024;
pub(super) const MEMORY: &str = "restored definitions exceed memory limit";
pub(super) const TIMEOUT: &str = "snapshot import deadline exceeded";
pub(super) const ALLOCATION: &str = "snapshot allocation failed";

pub(in crate::runtime) struct Budget<const VERSION: u16> {
    pub(super) deadline: Deadline<VERSION>,
    pub(super) cleanup: super::teardown::Cleanup,
    limit: usize,
    allocated: Cell<usize>,
    derived: Cell<usize>,
    depth: usize,
    native: usize,
    integer_words: usize,
}

impl<const VERSION: u16> Budget<VERSION> {
    // The encoder checks all sections against the same borrowed grammar
    // without creating a staging session or installing any symbols.
    pub(super) fn checking(deadline: Deadline<VERSION>) -> Self {
        Self {
            deadline,
            cleanup: Default::default(),
            limit: MAX_STAGED,
            allocated: Cell::new(0),
            derived: Cell::new(0),
            depth: 0,
            native: usize::MAX,
            integer_words: usize::MAX,
        }
    }

    pub(super) fn arm(stage: &mut Session, deadline: Deadline<VERSION>) -> Result<Self> {
        deadline.poll(Phase::Baseline)?;
        let limits = stage.resource_limits;
        let limit = stage
            .current_memory_limit
            .into_iter()
            .chain(limits.eval_memory_limit)
            .fold(MAX_STAGED, usize::min);
        // A failed charge on an active route must survive the cold reseed.
        if stage.current_memory_limit.is_some()
            && stage
                .accounting_route
                .as_ref()
                .is_some_and(|route| route.total_bytes.is_none())
        {
            return Err(MEMORY);
        }
        stage.current_memory_limit = Some(limit);
        stage
            .accounting_context()
            .and_then(|context| context.arm_stage())
            .ok_or(MEMORY)?;
        let baseline = stage
            .checkpoint_memory_proxy_bytes()
            .filter(|&n| n <= limit)
            .ok_or(MEMORY)?;
        deadline.poll(Phase::Baseline)?;
        Ok(Self {
            limit,
            allocated: Cell::new(baseline),
            depth: limits.recursion_limit,
            native: limits.native_stack_limit,
            integer_words: limits.integer_work_limit,
            ..Self::checking(deadline)
        })
    }

    pub(super) fn poll(&self, phase: Phase) -> Result<()> {
        self.deadline.poll(phase)
    }

    pub(super) fn check_stage(&self, stage: &Session) -> Result<()> {
        self.check_held(stage.checkpoint_memory_proxy_bytes())
    }

    pub(super) fn check_running(&self, stage: &Session) -> Result<()> {
        self.check_held(
            stage
                .accounting_route
                .as_ref()
                .and_then(|route| route.total_bytes),
        )
    }

    fn check_held(&self, total: Option<usize>) -> Result<()> {
        if self.allocated.get() > self.limit {
            return Err(MEMORY);
        }
        total
            .and_then(|held| held.checked_add(self.derived.get()))
            .filter(|&bytes| bytes <= self.limit)
            .map(|_| ())
            .ok_or(MEMORY)
    }

    // Only for passes which return no new storage. For example, borrowed
    // validation returns the already charged rows inside a Checked token.
    pub(super) fn scratch<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let mark = self.allocated.get();
        let result = f()?;
        self.allocated.set(mark);
        Ok(result)
    }

    pub(super) fn depth(&self, depth: usize) -> Result<()> {
        // Zero disables evaluation. Restore never enters the evaluator.
        if self.depth != 0 && depth > self.depth {
            return Err("expression depth or node limit");
        }
        self.cleanup.note_depth(depth);
        // Leave room for bounded drop glue on the resulting Expr and
        // MatcherNode trees, including when discarding a failed stage.
        let reserve = depth
            .checked_mul(4096)
            .ok_or("snapshot native stack limit")?;
        if snapshot_stack_headroom::<VERSION>(self.native).is_none_or(|n| n < reserve) {
            return Err("snapshot native stack limit");
        }
        Ok(())
    }

    pub(super) fn integer(&self, bits: usize) -> Result<()> {
        if bits.div_ceil(64) > self.integer_words {
            return Err("snapshot integer work limit");
        }
        Ok(())
    }

    // BigInt primitives operate on at most two 4 KiB magnitudes per
    // rational. Allow scratch for the operands, copies and intermediate
    // products or remainders. A primitive is one cooperative clock step.
    pub(super) fn number<T>(&self, words: usize, compute: impl FnOnce() -> Result<T>) -> Result<T> {
        self.poll(Phase::Number)?;
        self.scratch(|| self.slots::<[u64; 4]>(words))?;
        let result = compute();
        self.poll(Phase::Number)?;
        result
    }

    pub(super) fn charge(&self, bytes: usize) -> Result<()> {
        let new = self
            .allocated
            .get()
            .checked_add(bytes)
            .filter(|&n| n <= self.limit)
            .ok_or(MEMORY)?;
        self.allocated.set(new);
        Ok(())
    }

    pub(in crate::runtime) fn slots<T>(&self, count: usize) -> Result<()> {
        self.charge(count.checked_mul(size_of::<T>()).ok_or(MEMORY)?)
    }

    // Book retained storage absent from the normal proxy. The corresponding
    // allocation is separately charged to the working set by slots or vec.
    pub(super) fn derived(&self, bytes: usize) -> Result<()> {
        self.derived
            .set(self.derived.get().checked_add(bytes).ok_or(MEMORY)?);
        Ok(())
    }

    // Hash tables use power-of-two bucket counts and leave empty slots
    // for probing. Charge bucket storage, control bytes and the end group.
    pub(super) fn table<T>(&self, count: usize) -> Result<()> {
        if count != 0 {
            let buckets = count
                .checked_mul(8)
                .ok_or(MEMORY)?
                .div_ceil(7)
                .max(4)
                .checked_next_power_of_two()
                .ok_or(MEMORY)?;
            self.slots::<T>(buckets)?;
            self.charge(buckets.checked_add(16).ok_or(MEMORY)?)?;
        }
        Ok(())
    }

    pub(in crate::runtime) fn vec<T>(&self, count: usize) -> Result<Vec<T>> {
        self.slots::<T>(count)?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| ALLOCATION)?;
        Ok(out)
    }

    pub(super) fn flags(&self, count: usize) -> Result<Vec<bool>> {
        let mut flags = self.vec(count)?;
        flags.resize(count, false);
        Ok(flags)
    }

    pub(super) fn push<T>(&self, values: &mut Vec<T>, value: T) -> Result<()> {
        if values.len() == values.capacity() {
            let extra = values.len().max(1);
            // A realloc may copy before releasing the old buffer. Check
            // that transient peak, then retain just the increase.
            let next = values.len().checked_add(extra).ok_or(MEMORY)?;
            self.scratch(|| self.slots::<T>(next))?;
            self.slots::<T>(extra)?;
            values.try_reserve_exact(extra).map_err(|_| ALLOCATION)?;
        }
        values.push(value);
        Ok(())
    }

    pub(super) fn discard<T>(&self, values: Vec<T>) -> Result<()> {
        let capacity = values.capacity();
        self.release_vec(values.into_iter(), capacity)
    }

    pub(super) fn release_vec<T>(
        &self,
        values: std::vec::IntoIter<T>,
        capacity: usize,
    ) -> Result<()> {
        drop(values);
        let bytes = capacity.checked_mul(size_of::<T>()).ok_or(MEMORY)?;
        self.allocated
            .set(self.allocated.get().checked_sub(bytes).ok_or(MEMORY)?);
        Ok(())
    }

    pub(super) fn text(&self, value: &str) -> Result<String> {
        self.charge(value.len())?;
        let mut copy = String::new();
        copy.try_reserve_exact(value.len())
            .map_err(|_| ALLOCATION)?;
        copy.push_str(value);
        Ok(copy)
    }
}

impl<const VERSION: u16> Budget<VERSION> {
    pub(super) fn stack<T>(&self) -> Stack<'_, T, VERSION> {
        Stack {
            budget: self,
            items: Vec::new(),
        }
    }
}

// Reclaim scratch space for the next rule, including on early return.
pub(super) struct Stack<'a, T, const VERSION: u16> {
    budget: &'a Budget<VERSION>,
    items: Vec<T>,
}

impl<T, const VERSION: u16> Stack<'_, T, VERSION> {
    pub(super) fn push(&mut self, item: T) -> Result<()> {
        self.budget.push(&mut self.items, item)
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    pub(super) fn pop(&mut self) -> Option<T> {
        self.items.pop()
    }
}

impl<T, const VERSION: u16> Drop for Stack<'_, T, VERSION> {
    fn drop(&mut self) {
        let bytes = self.items.capacity().saturating_mul(size_of::<T>());
        let allocated = &self.budget.allocated;
        allocated.set(allocated.get().checked_sub(bytes).unwrap_or(usize::MAX));
    }
}

#[cfg(test)]
mod tests;
