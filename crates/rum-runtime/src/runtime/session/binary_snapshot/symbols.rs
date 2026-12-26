//! Keys use borrowed text. On input a tagged payload is rank + 1 until
//! validation succeeds and the whole class interval has been reserved.

use super::wire::{MAX_ROWS, Section, Writer};
use super::{Result, SYSTEM_CONTEXT, Symbol};
use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};
use std::collections::BTreeSet;

pub(super) type Key<'a> = (&'a str, &'a str, u64);

pub(super) fn key(symbol: &Symbol) -> Key<'_> {
    (
        symbol.context(),
        symbol.name(),
        symbol.identity().unwrap_or(0),
    )
}

fn valid_part(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_alphabetic() || ch == '$')
        && chars.all(|ch| ch.is_alphanumeric() || ch == '$')
}

pub(super) fn valid_context(context: &str) -> bool {
    context
        .strip_suffix('`')
        .is_some_and(|body| body.split('`').all(valid_part))
}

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
    match FreshClass::from_fresh_id(id) {
        None => Err("invalid identity tag or payload"),
        Some(FreshClass::Sealed) => Err("sealed symbol has no supported unit link"),
        class => Ok(class),
    }
}

pub(super) struct Index<'a> {
    pub(super) keys: Vec<Key<'a>>,
}

impl<'a> Index<'a> {
    pub(super) fn sorted(keys: BTreeSet<Key<'a>>) -> Result<Self> {
        if keys.len() > MAX_ROWS {
            return Err("too many symbols");
        }
        Ok(Self {
            keys: keys.into_iter().collect(),
        })
    }

    pub(super) fn index(&self, key: Key<'_>) -> Result<usize> {
        self.keys.binary_search(&key).map_err(|_| "missing symbol")
    }

    pub(super) fn get(&self, i: usize) -> Result<Key<'a>> {
        self.keys.get(i).copied().ok_or("invalid symbol link")
    }

    pub(super) fn write(&self, out: &mut Writer) -> Result<()> {
        // Rank by allocation order within each class across *all* spellings.
        // Interner IDs, allocation gaps and occurrence order are irrelevant.
        let mut local = Vec::new();
        let mut alpha = Vec::new();
        for &symbol in &self.keys {
            let Some(class) = validate(symbol)? else {
                continue;
            };
            let id = symbol.2;
            if id & MAX_SERIAL > class.last_serial() {
                return Err("unallocated fresh identity");
            }
            match class {
                FreshClass::Local => local.push(id),
                FreshClass::Alpha => alpha.push(id),
                FreshClass::Sealed => return Err("unsupported sealed identity"),
            }
        }
        for ids in [&mut local, &mut alpha] {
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
                    let (class, ids) = if id & FreshClass::Local.tag() != 0 {
                        (1, &local)
                    } else {
                        (3, &alpha)
                    };
                    out.byte(class)?;
                    out.index(ids.binary_search(&id).map_err(|_| "missing fresh rank")?)?;
                }
            }
            Ok(())
        })
    }

    pub(super) fn read(Section { count, mut data }: Section<'a>) -> Result<Self> {
        let mut keys = Vec::new();
        let mut ranks = BTreeSet::new();
        for _ in 0..count {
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
                tag @ (1 | 3) => {
                    let class = if tag == 1 {
                        FreshClass::Local
                    } else {
                        FreshClass::Alpha
                    };
                    let rank = data.index()?;
                    if rank >= count || !ranks.insert((class, rank)) {
                        return Err("invalid or duplicate fresh rank");
                    }
                    class.tag() | (rank as u64 + 1)
                }
                2 => return Err("unsupported sealed identity"),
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
        for class in [FreshClass::Local, FreshClass::Alpha] {
            let sequence = ranks.range((class, 0)..=(class, usize::MAX));
            if sequence
                .enumerate()
                .any(|(expected, &(_, rank))| rank != expected)
            {
                return Err("non-contiguous fresh ranks");
            }
        }
        Ok(Self { keys })
    }

    pub(super) fn intern(mut self) -> Result<Vec<Symbol>> {
        for class in [FreshClass::Local, FreshClass::Alpha] {
            let count = self
                .keys
                .iter()
                .filter(|row| row.2 & class.tag() != 0)
                .count();
            if count == 0 {
                continue;
            }
            let block = class
                .reserve(count as u64)
                .ok_or("fresh identity space exhausted")?;
            for (_, _, id) in &mut self.keys {
                if *id & class.tag() != 0 {
                    let rank = (*id & MAX_SERIAL)
                        .checked_sub(1)
                        .ok_or("missing fresh payload")?;
                    *id = block.identity(rank).ok_or("invalid reserved rank")?;
                }
            }
        }
        Symbol::intern_snapshot_symbols(&self.keys).ok_or("symbol interner capacity exhausted")
    }
}
