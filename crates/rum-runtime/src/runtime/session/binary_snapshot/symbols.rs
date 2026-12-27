//! Keys use borrowed text. On input a tagged payload is rank + 1 until
//! validation succeeds and the whole class interval has been reserved.

use super::budget::{ALLOCATION, Budget, Phase};
use super::wire::{MAX_ROWS, Section, Writer};
use super::{Result, SYSTEM_CONTEXT, Session, Symbol};
use crate::runtime::Attribute;
use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};
use std::collections::BTreeSet;

mod intern;
pub(super) use intern::intern;

pub(super) type Key<'a> = (&'a str, &'a str, u64);

// Wire class n uses FRESH[n - 1]. Rank sets are independent of spelling.
const FRESH: [FreshClass; 3] = [FreshClass::Local, FreshClass::Sealed, FreshClass::Alpha];

// Even malformed mixed tags containing the sealed bit must be
// accounted for as private before omission.
#[inline]
pub(super) fn has_sealed_marker(symbol: &Symbol) -> bool {
    symbol.identity().unwrap_or(0) & FreshClass::Sealed.tag() != 0
}

#[inline]
pub(super) fn key(symbol: &Symbol) -> Key<'_> {
    (
        symbol.context(),
        symbol.name(),
        symbol.identity().unwrap_or(0),
    )
}

#[inline]
fn valid_part(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_alphabetic() || ch == '$')
        && chars.all(|ch| ch.is_alphanumeric() || ch == '$')
}

#[inline]
pub(super) fn valid_context(context: &str) -> bool {
    context
        .strip_suffix('`')
        .is_some_and(|body| body.split('`').all(valid_part))
}

#[inline]
fn validate((context, name, id): Key<'_>) -> Result<Option<FreshClass>> {
    if !valid_context(context) || !valid_part(name) {
        return Err("invalid symbol text");
    }
    if context == SYSTEM_CONTEXT && id != 0 {
        return Err("unsupported System identity");
    }
    if id <= MAX_SERIAL {
        return Ok(None);
    }
    FreshClass::from_fresh_id(id)
        .map(Some)
        .ok_or("invalid identity tag or payload")
}

pub(super) struct Index<'a> {
    pub(super) keys: Vec<Key<'a>>,
}

impl<'a> Index<'a> {
    #[inline]
    pub(super) fn sorted(keys: BTreeSet<Key<'a>>) -> Result<Self> {
        if keys.len() > MAX_ROWS {
            return Err("too many symbols");
        }
        let mut sorted = Vec::new();
        sorted
            .try_reserve_exact(keys.len())
            .map_err(|_| ALLOCATION)?;
        sorted.extend(keys);
        Ok(Self { keys: sorted })
    }

    #[inline]
    pub(super) fn index(&self, key: Key<'_>) -> Result<usize> {
        self.keys.binary_search(&key).map_err(|_| "missing symbol")
    }

    #[inline]
    pub(super) fn get(&self, i: usize) -> Result<Key<'a>> {
        self.keys.get(i).copied().ok_or("invalid symbol link")
    }

    pub(super) fn write<const VERSION: u16>(&self, out: &mut Writer<'_, VERSION>) -> Result<()> {
        // Rank by allocation order within each class across *all* spellings.
        // Interner IDs, allocation gaps and occurrence order are irrelevant.
        let mut ranks = FRESH.map(|_| Vec::new());
        for &symbol in &self.keys {
            let Some(class) = validate(symbol)? else {
                continue;
            };
            let id = symbol.2;
            if id & MAX_SERIAL > class.last_serial() {
                return Err("unallocated fresh identity");
            }
            let group = &mut ranks[class_index(id)?];
            group.try_reserve(1).map_err(|_| ALLOCATION)?;
            group.push(id);
        }
        for ids in &mut ranks {
            ids.sort_unstable();
            if ids.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err("fresh identity has multiple spellings");
            }
        }
        out.section(self.keys.len(), |out| {
            for &(context, name, id) in &self.keys {
                out.text(context)?;
                out.text(name)?;
                if id <= MAX_SERIAL {
                    out.byte(0)?;
                    out.counter(id)?;
                } else {
                    let group = class_index(id)?;
                    out.byte(group as u8 + 1)?;
                    out.index(
                        ranks[group]
                            .binary_search(&id)
                            .map_err(|_| "missing fresh rank")?,
                    )?;
                }
            }
            Ok(())
        })
    }

    pub(super) fn read<const VERSION: u16>(
        Section { count, mut data }: Section<'a, VERSION>,
        budget: &Budget<VERSION>,
    ) -> Result<Self> {
        let mut keys = budget.vec(count)?;
        let mut ranks = budget.vec(count)?;
        ranks.resize(count, 0u8);
        for _ in 0..count {
            budget.poll(Phase::Symbols)?;
            let context = data.text()?;
            let name = data.text()?;
            let id = match data.byte()? {
                0 => {
                    let generation = data.counter()?;
                    if generation > MAX_SERIAL {
                        return Err("generation contains reserved bits");
                    }
                    generation
                }
                tag @ 1..=3 => {
                    let class = FRESH[usize::from(tag - 1)];
                    let rank = data.index()?;
                    let bit = 1 << tag;
                    if rank >= count || ranks[rank] & bit != 0 {
                        return Err("invalid or duplicate fresh rank");
                    }
                    ranks[rank] |= bit;
                    class.tag() | (rank as u64 + 1)
                }
                _ => return Err("unknown symbol class"),
            };
            let symbol = (context, name, id);
            validate(symbol)?;
            if keys.last().is_some_and(|last| *last >= symbol) {
                return Err("unsorted or duplicate symbol key");
            }
            keys.push(symbol);
        }
        data.finish()?;
        let mut previous = u8::MAX;
        for mask in ranks {
            budget.poll(Phase::Symbols)?;
            if mask & !previous != 0 {
                return Err("non-contiguous fresh ranks");
            }
            previous = mask;
        }
        Ok(Self { keys })
    }

    // Legitimate handles always precede the new interval. A manufactured
    // future handle cannot be assumed disjoint from its remapped namesake.
    #[inline]
    pub(super) fn existing(&self, s: &Symbol) -> Result<Option<usize>> {
        let (context, name, id) = key(s);
        if id <= MAX_SERIAL {
            return Ok(self.index(key(s)).ok());
        }
        if let Some(class) = FreshClass::from_fresh_id(id) {
            if id & MAX_SERIAL > class.last_serial() {
                let i = self
                    .keys
                    .partition_point(|k| *k < (context, name, class.tag()));
                if self.keys.get(i).is_some_and(|&(c, n, rank)| {
                    (c, n) == (context, name) && rank & !MAX_SERIAL == class.tag()
                }) {
                    return Err("unallocated fresh identity");
                }
            }
        }
        Ok(None)
    }

    // Outside System, protection comes only from explicit target attributes.
    pub(super) fn protected<const VERSION: u16>(
        &self,
        stage: &Session,
        budget: &Budget<VERSION>,
    ) -> Result<Vec<bool>> {
        let mut protected = budget.flags(self.keys.len())?;
        for (s, attributes) in &stage.attributes {
            budget.poll(Phase::Validate)?;
            if let Some(i) = self.existing(s)? {
                protected[i] = attributes.contains(Attribute::Protected);
            }
        }
        Ok(protected)
    }
}

#[inline]
fn class_index(id: u64) -> Result<usize> {
    FRESH
        .iter()
        .position(|class| id & !MAX_SERIAL == class.tag())
        .ok_or("invalid identity tag or payload")
}
