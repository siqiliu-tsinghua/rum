//! Import-side interner sizing and monotonic process identity reservation.

use super::super::budget::MEMORY;
use super::{Budget, FRESH, Index, Key, MAX_SERIAL, Phase, Result, Symbol};
use rum_core::expr::SymbolText;

// Charge the batch as if every distinct pair and both of its strings
// were new. Existing, unrelated process tables are outside the stage.
fn preflight<const VERSION: u16>(keys: &[Key<'_>], budget: &Budget<VERSION>) -> Result<()> {
    budget.slots::<Symbol>(keys.len())?;
    let mut previous = None;
    let mut pairs = 0usize;
    for &(context, name, _) in keys {
        budget.poll(Phase::Remap)?;
        if previous != Some((context, name)) {
            budget.charge(context.len().checked_add(name.len()).ok_or(MEMORY)?)?;
            previous = Some((context, name));
            pairs += 1;
        }
    }
    budget.slots::<SymbolText>(pairs)?;
    budget.table::<((usize, usize), &SymbolText)>(pairs)?;
    budget.table::<&str>(pairs.checked_mul(2).ok_or(MEMORY)?)
}

impl Index<'_> {
    pub(in crate::runtime::session::binary_snapshot) fn intern<const VERSION: u16>(
        mut self,
        budget: &Budget<VERSION>,
    ) -> Result<Vec<Symbol>> {
        let mut counts = FRESH.map(|class| (class, 0u64));
        preflight(&self.keys, budget)?;
        for &(_, _, id) in &self.keys {
            budget.poll(Phase::Remap)?;
            for (class, count) in &mut counts {
                if id & class.tag() != 0 {
                    *count += 1;
                }
            }
        }
        // Check every class before consuming any interval. The atomic
        // reservation still checks for intervening concurrent allocations.
        for (class, count) in counts {
            if count > MAX_SERIAL - class.last_serial() {
                return Err("fresh identity space exhausted");
            }
        }
        for (class, count) in counts {
            if count == 0 {
                continue;
            }
            budget.poll(Phase::Remap)?;
            let block = class.reserve_before(count, budget.deadline.until);
            budget.poll(Phase::Remap)?;
            let block = block.ok_or("fresh identity space exhausted")?;
            for (_, _, id) in &mut self.keys {
                budget.poll(Phase::Remap)?;
                if *id & class.tag() != 0 {
                    let rank = (*id & MAX_SERIAL)
                        .checked_sub(1)
                        .ok_or("missing fresh payload")?;
                    *id = block.identity(rank).ok_or("invalid reserved rank")?;
                }
            }
        }
        commit(&self.keys, budget)
    }
}

pub(in crate::runtime::session::binary_snapshot) fn intern<const VERSION: u16>(
    keys: &[Key<'_>],
    budget: &Budget<VERSION>,
) -> Result<Vec<Symbol>> {
    preflight(keys, budget)?;
    commit(keys, budget)
}

fn commit<const VERSION: u16>(keys: &[Key<'_>], budget: &Budget<VERSION>) -> Result<Vec<Symbol>> {
    budget.poll(Phase::Intern)?;
    let result = Symbol::intern_snapshot_symbols((keys, budget.deadline.until));
    budget.poll(Phase::Intern)?;
    result.ok_or("symbol interner capacity exhausted")
}
