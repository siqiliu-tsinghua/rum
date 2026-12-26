//! Cold, checked bridge for the runtime's validated symbol table.

use super::{
    NonZeroU64, Symbol, SymbolInterner, canonical_static_str, intern_pair, symbol_interner,
};
use std::sync::TryLockError;
use std::time::{Duration, Instant};

type Key<'a> = (&'a str, &'a str, u64);

// Local to this private module. Keep the slice-only form of the hidden
// bridge bounded too. The runtime passes its original absolute deadline.
pub struct Batch<'a> {
    rows: &'a [Key<'a>],
    until: Instant,
}

impl<'a, T: AsRef<[Key<'a>]> + ?Sized> From<&'a T> for Batch<'a> {
    fn from(rows: &'a T) -> Self {
        let now = Instant::now();
        Self {
            rows: rows.as_ref(),
            until: now.checked_add(Duration::from_secs(2)).unwrap_or(now),
        }
    }
}

impl<'a> From<(&'a [Key<'a>], Instant)> for Batch<'a> {
    fn from((rows, until): (&'a [Key<'a>], Instant)) -> Self {
        Self { rows, until }
    }
}

impl Symbol {
    /// Intern a validated list sorted by (context, name), optionally paired
    /// with the import deadline. Identities have been assigned by the runtime.
    #[doc(hidden)]
    #[cold]
    pub fn intern_snapshot_symbols<'a>(batch: impl Into<Batch<'a>>) -> Option<Vec<Self>> {
        Self::intern_batch(batch.into())
    }

    #[cold]
    fn intern_batch(Batch { rows, until }: Batch<'_>) -> Option<Vec<Self>> {
        let check = || (Instant::now() < until).then_some(());
        check()?;
        let mut symbols = Vec::new();
        symbols.try_reserve_exact(rows.len()).ok()?;
        let mut count = 0usize;
        let mut previous = None;
        for &(context, name, _) in rows {
            check()?;
            if previous != Some((context, name)) {
                count = count.checked_add(1)?;
                previous = Some((context, name));
            }
        }
        let mut interner = loop {
            check()?;
            match symbol_interner().try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(_)) => return None,
                Err(TryLockError::WouldBlock) => std::thread::yield_now(),
            }
        };
        // Even if every pair is new, preserve room for the next dense ID.
        check()?;
        checked_capacity(interner.pairs.len(), count)?;
        interner.pairs.try_reserve(count).ok()?;
        check()?;
        interner.strings.try_reserve(count.checked_mul(2)?).ok()?;
        let mut rest = rows;
        while let Some(&(context, name, _)) = rest.first() {
            check()?;
            ensure_text(&mut interner, context)?;
            ensure_text(&mut interner, name)?;
            let text = intern_pair(&mut interner, context, name).ok()?;
            while let Some((&(c, n, identity), tail)) = rest.split_first() {
                check()?;
                if (c, n) != (context, name) {
                    break;
                }
                symbols.push(Self {
                    id: text.id,
                    identity: NonZeroU64::new(identity),
                    text,
                });
                rest = tail;
            }
        }
        check()?;
        Some(symbols)
    }
}

// Pre-seed variable-length text so the normal pair constructor only ever
// needs fixed-size storage. Both hash tables have already reserved space.
fn ensure_text(interner: &mut SymbolInterner, value: &str) -> Option<()> {
    if canonical_static_str(value).is_none() && !interner.strings.contains(value) {
        let mut owned = String::new();
        owned.try_reserve_exact(value.len()).ok()?;
        owned.push_str(value);
        interner.strings.insert(owned.leak());
    }
    Some(())
}

fn checked_capacity(current: usize, additional: usize) -> Option<u32> {
    u32::try_from(current.checked_add(additional)?).ok()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod deadline;
