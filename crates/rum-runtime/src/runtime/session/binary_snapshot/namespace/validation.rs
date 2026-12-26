//! Validate cross-links before any process allocation or interning.

use super::super::{
    Result, SYSTEM_CONTEXT, Session,
    budget::{ALLOCATION, Budget, Phase},
    symbols::{Index, valid_context},
    wire::MAX_ROWS,
};
use super::{ACTIVE, EMPTY, GC, Namespace, REMOVED, STUB, covers};
use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};
use crate::runtime::{Attribute, Symbol, SymbolDefinition};

impl Namespace<'_> {
    pub(in crate::runtime::session::binary_snapshot) fn validate(
        &self,
        index: &Index<'_>,
        owners: &[bool],
        used: &mut [bool],
        target: Option<(&Session, &[bool])>,
        budget: Option<&Budget>,
    ) -> Result<()> {
        let poll = || budget.map_or(Ok(()), |b| b.poll(Phase::Validate));
        self.high
            .checked_add(MAX_ROWS as u64 + 1)
            .ok_or("gensym counter overflow")?;
        let contexts = self.contexts(index, owners, budget)?;
        for &prefix in &self.packages {
            poll()?;
            if !valid_context(prefix) || prefix == SYSTEM_CONTEXT || !covers(prefix, &contexts) {
                return Err("invalid or unrelated package prefix");
            }
        }
        // ACTIVE links are sorted by symbol index, hence by spelling.
        let mut generations = Vec::new();
        if let Some(b) = budget {
            b.slots::<((&str, &str), u64)>(self.links[ACTIVE].len())?;
        }
        generations
            .try_reserve_exact(self.links[ACTIVE].len())
            .map_err(|_| ALLOCATION)?;
        for (tag, links) in self.links.iter().enumerate() {
            for &i in links {
                poll()?;
                let (context, name, id) = index.get(i)?;
                if context == SYSTEM_CONTEXT {
                    return Err("System namespace override");
                }
                if FreshClass::from_fresh_id(id) == Some(FreshClass::Sealed) {
                    return Err("sealed namespace override");
                }
                if target.is_some_and(|(_, protected)| protected[i]) {
                    return Err("protected namespace override");
                }
                match tag {
                    ACTIVE => {
                        if id == 0 || id > MAX_SERIAL {
                            return Err("invalid active generation");
                        }
                        if generations
                            .last()
                            .is_some_and(|&(key, _)| key == (context, name))
                        {
                            return Err("duplicate active generation");
                        }
                        generations.push(((context, name), id));
                    }
                    EMPTY if owners[i] => return Err("reservation also has a definition"),
                    REMOVED
                        if owners[i]
                            || self.links[EMPTY].binary_search(&i).is_ok()
                            || self.links[STUB].binary_search(&i).is_ok() =>
                    {
                        return Err("removed symbol has state");
                    }
                    GC if !valid_candidate(name, id, self.high)
                        || self.links[REMOVED].binary_search(&i).is_ok() =>
                    {
                        return Err("invalid GC candidate");
                    }
                    _ => {}
                }
                if matches!(tag, ACTIVE | EMPTY | STUB) {
                    used[i] = true;
                }
            }
        }
        let generation = |key| {
            generations
                .binary_search_by_key(&key, |&(k, _)| k)
                .map_or(0, |i| generations[i].1)
        };
        // Changing resolution of a protected plain spelling is also a write.
        if let Some((stage, ..)) = target {
            for (name, attributes) in &stage.attributes {
                poll()?;
                if name.identity().is_none()
                    && generation((name.context(), name.name())) != 0
                    && attributes.contains(Attribute::Protected)
                {
                    return Err("protected namespace override");
                }
            }
        }
        if used.contains(&false) {
            return Err("unreachable symbol");
        }
        for (i, &(context, name, id)) in index.keys.iter().enumerate() {
            poll()?;
            if id > MAX_SERIAL {
                continue;
            }
            let active = generation((context, name));
            if id > active || (id == active && self.links[REMOVED].binary_search(&i).is_ok()) {
                return Err("inconsistent generation");
            }
        }
        Ok(())
    }

    pub(in crate::runtime::session::binary_snapshot) fn reserve_owners(
        &self,
        stage: &mut Session,
        owners: &[bool],
        budget: &Budget,
    ) -> Result<()> {
        let mut additional = self.links[EMPTY].len();
        for &owner in owners {
            budget.poll(Phase::Validate)?;
            additional += usize::from(owner);
        }
        let required = stage
            .definitions
            .len()
            .checked_add(additional)
            .ok_or(super::super::budget::MEMORY)?;
        if required > stage.definitions.capacity() {
            budget.table::<(Symbol, SymbolDefinition)>(required)?;
        }
        stage
            .definitions
            .try_reserve(additional)
            .map_err(|_| ALLOCATION)
    }
}

fn valid_candidate(name: &str, id: u64, high: u64) -> bool {
    if id > MAX_SERIAL {
        return FreshClass::from_fresh_id(id) == Some(FreshClass::Local);
    }
    name.rsplit_once('$').is_some_and(|(stem, suffix)| {
        !stem.is_empty()
            && !suffix.starts_with('0')
            && suffix.parse::<u64>().is_ok_and(|n| n > 0 && n <= high)
    })
}
