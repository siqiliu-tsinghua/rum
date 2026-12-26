//! Validate cross-links before any process allocation or interning.

use super::super::{
    Result, SYSTEM_CONTEXT, Session,
    symbols::{Index, valid_context},
    wire::MAX_ROWS,
};
use super::{ACTIVE, EMPTY, GC, Namespace, REMOVED, STUB, covers};
use crate::runtime::scoping::identity::{FreshClass, MAX_SERIAL};
use std::collections::BTreeMap;

impl Namespace<'_> {
    pub(in crate::runtime::session::binary_snapshot) fn validate(
        &self,
        index: &Index<'_>,
        owners: &[bool],
        used: &mut [bool],
        target: Option<&Session>,
    ) -> Result<()> {
        // Leave room to skip every possible reservation in an imported image.
        self.high
            .checked_add(MAX_ROWS as u64 + 1)
            .ok_or("gensym counter overflow")?;
        let contexts = self.contexts(index, owners)?;
        for &prefix in &self.packages {
            if !valid_context(prefix) || prefix == SYSTEM_CONTEXT || !covers(prefix, &contexts) {
                return Err("invalid or unrelated package prefix");
            }
        }
        let mut generations = BTreeMap::new();
        for (tag, links) in self.links.iter().enumerate() {
            for &i in links {
                let (context, name, id) = index.get(i)?;
                if context == SYSTEM_CONTEXT {
                    return Err("System namespace override");
                }
                match tag {
                    ACTIVE => {
                        if id == 0 || id > MAX_SERIAL {
                            return Err("invalid active generation");
                        }
                        if generations.insert((context, name), id).is_some() {
                            return Err("duplicate active generation");
                        }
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
        // An active generation changes lookup for the target's *plain*
        // spelling. Checking only the incoming handle would miss this.
        if let Some(stage) = target {
            for name in stage.attributes.keys() {
                if name.identity().is_none()
                    && generations.contains_key(&(name.context(), name.name()))
                    && stage.symbol_is_protected(name)
                {
                    return Err("protected namespace override");
                }
            }
        }
        if used.contains(&false) {
            return Err("unreachable symbol");
        }
        for (i, &(context, name, id)) in index.keys.iter().enumerate() {
            if id > MAX_SERIAL {
                continue;
            }
            let active = generations.get(&(context, name)).copied().unwrap_or(0);
            if id > active || (id == active && self.links[REMOVED].binary_search(&i).is_ok()) {
                return Err("inconsistent generation");
            }
        }
        Ok(())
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
