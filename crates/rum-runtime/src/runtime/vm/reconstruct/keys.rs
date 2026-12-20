//! KeyValuePattern visits matching rule kinds in input order. A first-match
//! search owns one table and unwinds its selected positions in place.
//! ReplaceList also saves suffixes outside this pattern, so each alternative
//! there needs an independent cursor over the same immutable table.
use super::matching::{Test, visit_capacity};
use super::*;
use std::sync::Arc;

type Pattern = (MatcherNode, MatcherNode, bool);

#[derive(FrameRootTrace)]
struct Table {
    patterns: Vec<Pattern>,
    candidates: Vec<AssociationEntryForm>,
}

#[derive(Clone, FrameRootTrace)]
struct Selection {
    position: usize,
    retry: Option<(usize, SymbolExprMap)>,
}

#[derive(Clone, FrameRootTrace)]
pub(super) struct Keys {
    table: Arc<Table>,
    entry: usize,
    // Positions before first are taken. Only out-of-order selections need
    // bits, so matching the leading keys in order needs no bitmap.
    first: usize,
    occupied: Vec<u64>,
    // Begins at the first retry. Intervening forced selections must also
    // unwind if a later pattern fails. ReplaceList saves whole cursors instead.
    trail: Vec<Selection>,
}

impl Keys {
    pub(super) fn new(patterns: Vec<Pattern>, candidates: Vec<AssociationEntryForm>) -> Self {
        Self {
            table: Arc::new(Table {
                patterns,
                candidates,
            }),
            entry: 0,
            first: 0,
            occupied: Vec::new(),
            trail: Vec::new(),
        }
    }

    fn available(&self, start: usize, delayed: bool) -> Option<usize> {
        (start..self.table.candidates.len()).find(|&i| {
            self.table.candidates[i].delayed == delayed
                && self
                    .occupied
                    .get(i / 64)
                    .is_none_or(|word| word & (1 << (i % 64)) == 0)
        })
    }

    fn select(&mut self, i: usize) {
        self.entry += 1;
        // No subsequent key can reuse the final position. In particular a
        // single-key miss can retry every candidate without a bitmap.
        if self.entry == self.table.patterns.len() {
            return;
        }
        if i == self.first {
            self.first += 1;
        } else {
            if self.occupied.len() <= i / 64 {
                self.occupied.resize(i / 64 + 1, 0);
            }
            self.occupied[i / 64] |= 1 << (i % 64);
        }
    }

    fn unwind(&mut self) -> Option<(usize, SymbolExprMap)> {
        while let Some(Selection { position: i, retry }) = self.trail.pop() {
            if self.entry < self.table.patterns.len() {
                if i < self.first {
                    self.first = i;
                } else {
                    self.occupied[i / 64] &= !(1 << (i % 64));
                }
            }
            self.entry -= 1;
            if retry.is_some() {
                return retry;
            }
        }
        None
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, 2 * size_of::<usize>() + size_of::<Table>());
        v.visit_vm_capacity(self.table.patterns.capacity(), size_of::<Pattern>());
        v.visit_vm_capacity(
            self.table.candidates.capacity(),
            size_of::<AssociationEntryForm>(),
        );
        for (key, value, _) in &self.table.patterns {
            visit_capacity(key, v);
            visit_capacity(value, v);
        }
        v.visit_vm_capacity(self.occupied.capacity(), size_of::<u64>());
        v.visit_vm_capacity(self.trail.capacity(), size_of::<Selection>());
        for selection in &self.trail {
            if let Some((_, bindings)) = &selection.retry {
                v.visit_vm_capacity(bindings.capacity(), size_of::<(Symbol, Expr)>());
            }
        }
    }
}

impl Reconstruction {
    pub(super) fn key_entry(&mut self, keys: Keys) {
        if self.matched {
            if let Some((_, _, delayed)) = keys.table.patterns.get(keys.entry) {
                if let Some(i) = keys.available(keys.first, *delayed) {
                    self.key_candidate(keys, i);
                    return;
                }
                self.matched = false;
            }
        }
        self.schedule_key_retry(keys);
    }

    // Preserve a separate VM turn per saved alternative even after success.
    // A failed key or value still consumes the entry continuation first.
    fn schedule_key_retry(&mut self, keys: Keys) {
        if !keys.trail.is_empty() {
            self.work.push(Work::Match(Test::KeyRetry(keys)));
        }
    }

    pub(super) fn retry_key(&mut self, mut keys: Keys) {
        if let Some((next, bindings)) = keys.unwind() {
            if self.matched {
                self.schedule_key_retry(keys);
            } else {
                self.bindings = bindings;
                self.matched = true;
                self.key_candidate(keys, next);
            }
        }
    }

    pub(super) fn key_candidate(&mut self, mut keys: Keys, i: usize) {
        let (key, value, delayed) = &keys.table.patterns[keys.entry];
        let pair = &keys.table.candidates[i];
        let key = Test::Node(key.clone(), pair.key.clone());
        let value = Test::Node(value.clone(), pair.value.clone());
        // One lookahead determines whether the original matcher would have
        // scheduled a retry. Do not construct its tests until that turn.
        let next = keys.available(i + 1, *delayed);
        if let Some(collection) = &mut self.collection {
            if let Some(next) = next {
                collection.save_key_choice(keys.clone(), next, self.bindings.clone(), &self.work);
            }
        } else if next.is_some() || !keys.trail.is_empty() {
            if keys.table.patterns.len() == 1 {
                keys.trail.reserve_exact(1);
            }
            keys.trail.push(Selection {
                position: i,
                retry: next.map(|n| (n, self.bindings.clone())),
            });
        }
        keys.select(i);
        let pending = keys.entry < keys.table.patterns.len() || !keys.trail.is_empty();
        self.work
            .push(Work::Match(Test::Keys(pending.then_some(keys))));
        self.work.push(Work::Match(value));
        self.work.push(Work::Match(key));
    }
}

#[cfg(test)]
mod storage;
#[cfg(test)]
mod tests;
