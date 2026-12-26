//! Cold, checked bridge for the runtime's validated symbol table.

use super::{NonZeroU64, Symbol, intern_pair, symbol_interner};

impl Symbol {
    /// Intern a validated list sorted by (context, name), with one lookup
    /// per distinct text pair. Identities have already been assigned by the
    /// runtime. Zero denotes an ordinary name without a generation.
    #[doc(hidden)]
    #[cold]
    pub fn intern_snapshot_symbols(rows: &[(&str, &str, u64)]) -> Option<Vec<Self>> {
        let mut symbols = Vec::new();
        symbols.try_reserve_exact(rows.len()).ok()?;
        let groups = || rows.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1));
        let count = groups().count();
        let mut interner = symbol_interner().lock().ok()?;
        // Even if every pair is new, preserve room for the next dense ID.
        checked_capacity(interner.pairs.len(), count)?;
        interner.pairs.try_reserve(count).ok()?;
        interner.strings.try_reserve(count.checked_mul(2)?).ok()?;
        for group in groups() {
            let &(context, name, _) = group.first()?;
            let text = intern_pair(&mut interner, context, name).ok()?;
            for &(_, _, identity) in group {
                symbols.push(Self {
                    id: text.id,
                    identity: NonZeroU64::new(identity),
                    text,
                });
            }
        }
        Some(symbols)
    }
}

fn checked_capacity(current: usize, additional: usize) -> Option<u32> {
    u32::try_from(current.checked_add(additional)?).ok()
}

#[cfg(test)]
mod tests;
