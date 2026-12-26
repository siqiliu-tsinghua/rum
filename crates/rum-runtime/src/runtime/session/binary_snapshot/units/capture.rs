//! Serialize the registration, never the live contents of private slots.

use super::super::{
    budget::ALLOCATION,
    symbols::{Key, key},
    values::{self, Nodes},
    wire::{MAX_ROWS, Writer},
};
use super::{Captured, Index, Result, Session, SourceUnit, Symbol};
use crate::runtime::scoping::packages::symbol_is_sealed_private;
use std::collections::{BTreeSet, HashSet};

pub(in crate::runtime::session::binary_snapshot) fn capture<'a>(
    session: &'a Session,
    nodes: &mut Nodes,
    keys: &mut BTreeSet<Key<'a>>,
) -> Result<Captured<'a>> {
    let count = session.sealed_units.len();
    if count > MAX_ROWS {
        return Err("too many rows");
    }
    let mut units = Vec::new();
    units.try_reserve_exact(count).map_err(|_| ALLOCATION)?;
    units.extend(&session.sealed_units);
    units.sort_unstable_by_key(|u| &u.package_context);
    let mut epochs = HashSet::new();
    epochs.try_reserve(count).map_err(|_| ALLOCATION)?;
    let mut exports = HashSet::new();
    let mut slots = HashSet::new();
    let mut remaining = MAX_ROWS;
    for unit in &units {
        if unit.epoch == 0
            || unit.epoch > session.next_source_unit_epoch
            || !epochs.insert(unit.epoch)
        {
            return Err("invalid sealed unit epoch");
        }
        let declared = unit.public.len() + unit.package_scope.len();
        remaining = remaining
            .checked_sub(declared)
            .and_then(|n| n.checked_sub(unit.private_index.len()))
            .ok_or("too many unit links")?;
        exports.try_reserve(declared).map_err(|_| ALLOCATION)?;
        slots
            .try_reserve(unit.private_index.len())
            .map_err(|_| ALLOCATION)?;
        for s in unit.public.iter().chain(&unit.package_scope) {
            if !exports.insert(*s) {
                return Err("duplicate unit link");
            }
            keys.insert(key(s));
        }
        let mut last = None;
        for (name, s) in &unit.private_index {
            let id = s.identity().ok_or("missing sealed identity")?;
            if name != s.name()
                || !symbol_is_sealed_private(s)
                || !slots.insert(*s)
                || last.is_some_and(|prev| prev != id)
            {
                return Err("invalid private slot");
            }
            // Registration mints a single interval, in private name order.
            last = id.checked_add(1);
            keys.insert(key(s));
        }
        if keys.len() > MAX_ROWS {
            return Err("too many symbols");
        }
        nodes.collect(&unit.held_wrapper, keys)?;
    }
    let captured = Captured {
        records: units,
        private: slots,
    };
    for s in session
        .removed_symbols
        .iter()
        .chain(&session.gc_candidate_gensyms)
    {
        captured.private_owner(s)?;
    }
    for s in session
        .attributes
        .keys()
        .chain(session.options.keys())
        .chain(session.syntax_information.keys())
        .chain(session.message_definitions.keys().map(|k| &k.symbol))
    {
        captured.private_owner(s)?;
        if exports.contains(s) {
            return Err("attached definition metadata is not supported");
        }
    }
    Ok(captured)
}

impl Captured<'_> {
    // Even an omitted private mutation must belong to a current slot.
    pub(in crate::runtime::session::binary_snapshot) fn private_owner(
        &self,
        symbol: &Symbol,
    ) -> Result<bool> {
        let private = symbol_is_sealed_private(symbol);
        if private && !self.private.contains(symbol) {
            return Err("orphaned sealed owner");
        }
        Ok(private)
    }
}

pub(in crate::runtime::session::binary_snapshot) fn write(
    units: &[&SourceUnit],
    index: &Index<'_>,
    out: &mut Writer,
) -> Result<()> {
    out.section(units.len(), |out| {
        for unit in units {
            out.text(&unit.package_context)?;
            for symbols in [&unit.public, &unit.package_scope] {
                out.index(symbols.len())?;
                for s in symbols {
                    out.index(index.index(key(s))?)?;
                }
            }
            out.index(unit.private_index.len())?;
            for (name, s) in &unit.private_index {
                out.text(name)?;
                out.index(index.index(key(s))?)?;
            }
            values::write(&unit.held_wrapper, index, out)?;
        }
        Ok(())
    })
}
