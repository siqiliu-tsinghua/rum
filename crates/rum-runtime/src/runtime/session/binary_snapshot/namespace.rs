//! Namespace links are sorted by role, then symbol index. A removal or GC
//! marker is meaningful only for a symbol already reachable in the image.

mod validation;

use super::symbols::{Index, Key, key};
use super::wire::{Section, Writer};
use super::{Result, Session, Symbol};
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::collections::BTreeSet;

const ACTIVE: usize = 0;
const REMOVED: usize = 1;
const EMPTY: usize = 2;
const STUB: usize = 3;
const GC: usize = 4;
const HIGH: usize = 5;
const PACKAGE: usize = 6;

#[derive(Default)]
pub(super) struct Namespace<'a> {
    links: [Vec<usize>; HIGH],
    high: u64,
    packages: Vec<&'a str>,
}

pub(super) fn collect<'a>(session: &'a Session, symbols: &mut BTreeSet<Key<'a>>) {
    for ((context, name), &generation) in &session.symbol_generations {
        symbols.insert((context, name, generation));
    }
    symbols.extend(session.declared_stubs.iter().map(key));
    for (symbol, definition) in &session.definitions {
        if definition.is_empty() {
            symbols.insert(key(symbol));
        }
    }
}

fn covers(prefix: &str, contexts: &BTreeSet<&str>) -> bool {
    !prefix.ends_with("`Private`")
        && contexts
            .range(prefix..)
            .next()
            .is_some_and(|ctx| ctx.starts_with(prefix))
}

impl<'a> Namespace<'a> {
    pub(super) fn capture(
        session: &'a Session,
        index: &Index<'_>,
        owners: &[bool],
    ) -> Result<Self> {
        let mut result = Self {
            high: session.next_generated_symbol_id,
            ..Self::default()
        };
        for ((context, name), &id) in &session.symbol_generations {
            result.links[ACTIVE].push(index.index((context, name, id))?);
        }
        for s in &session.declared_stubs {
            result.links[STUB].push(index.index(key(s))?);
        }
        for (s, definition) in &session.definitions {
            if definition.is_empty() {
                result.links[EMPTY].push(index.index(key(s))?);
            }
        }
        for s in &session.removed_symbols {
            if let Ok(i) = index.index(key(s)) {
                result.links[REMOVED].push(i);
            }
        }
        for s in &session.gc_candidate_gensyms {
            if let Ok(i) = index.index(key(s)) {
                result.links[GC].push(i);
            }
        }
        for group in &mut result.links {
            group.sort_unstable();
        }
        let contexts = result.contexts(index, owners)?;
        result.packages = session
            .loaded_packages
            .iter()
            .map(String::as_str)
            .filter(|prefix| covers(prefix, &contexts))
            .collect();
        result.packages.sort_unstable();
        result.packages.dedup();
        Ok(result)
    }

    fn contexts<'b>(&self, index: &Index<'b>, owners: &[bool]) -> Result<BTreeSet<&'b str>> {
        let mut contexts = BTreeSet::new();
        for (i, &owner) in owners.iter().enumerate() {
            if owner {
                contexts.insert(index.get(i)?.0);
            }
        }
        for &i in &self.links[EMPTY] {
            contexts.insert(index.get(i)?.0);
        }
        Ok(contexts)
    }

    pub(super) fn write(&self, out: &mut Writer) -> Result<()> {
        let count = self.links.iter().map(Vec::len).sum::<usize>() + 1 + self.packages.len();
        out.section(count, |out| {
            for (tag, links) in self.links.iter().enumerate() {
                for &i in links {
                    out.byte(tag as u8)?;
                    out.index(i)?;
                }
            }
            out.byte(HIGH as u8)?;
            out.counter(self.high)?;
            for &prefix in &self.packages {
                out.byte(PACKAGE as u8)?;
                out.text(prefix)?;
            }
            Ok(())
        })
    }

    pub(super) fn read(Section { count, mut data }: Section<'a>) -> Result<Self> {
        let mut result = Self::default();
        let mut last = None;
        for _ in 0..count {
            let tag = usize::from(data.byte()?);
            if last.is_some_and(|previous| previous > tag) {
                return Err("unsorted namespace");
            }
            match tag {
                ACTIVE..=GC => {
                    let i = data.index()?;
                    let group = &mut result.links[tag];
                    if group.last().is_some_and(|&prev| prev >= i) {
                        return Err("unsorted or duplicate namespace link");
                    }
                    group.push(i);
                }
                HIGH if last != Some(HIGH) => result.high = data.counter()?,
                PACKAGE if last.is_some_and(|previous| previous >= HIGH) => {
                    let prefix = data.text()?;
                    if result.packages.last().is_some_and(|&prev| prev >= prefix) {
                        return Err("unsorted or duplicate package");
                    }
                    result.packages.push(prefix);
                }
                _ => return Err("invalid namespace tag or high-water mark"),
            }
            last = Some(tag);
        }
        data.finish()?;
        if last.is_none_or(|tag| tag < HIGH) {
            return Err("missing high-water mark");
        }
        Ok(result)
    }

    pub(super) fn install(self, stage: &mut Session, symbols: &[Symbol]) -> Result<()> {
        for links in &self.links {
            for &i in links {
                if stage.symbol_is_protected(&symbols[i]) {
                    return Err("protected namespace override");
                }
            }
        }
        for &i in &self.links[ACTIVE] {
            let s = symbols[i];
            stage.symbol_generations.insert(
                (s.context().into(), s.name().into()),
                s.identity().ok_or("missing generation")?,
            );
        }
        for &i in &self.links[EMPTY] {
            stage.definitions.entry(symbols[i]).or_default();
        }
        stage
            .declared_stubs
            .extend(self.links[STUB].iter().map(|&i| symbols[i]));
        stage
            .removed_symbols
            .extend(self.links[REMOVED].iter().map(|&i| symbols[i]));
        stage.restore_gc_candidate_gensyms(self.links[GC].iter().map(|&i| symbols[i]).collect());
        stage.next_generated_symbol_id = self.high;
        if !self.packages.is_empty() {
            stage
                .context_path
                .retain(|ctx| self.packages.binary_search(&ctx.as_str()).is_err());
            stage
                .context_path
                .splice(..0, self.packages.iter().map(|s| s.to_string()));
            stage
                .loaded_packages
                .extend(self.packages.into_iter().map(str::to_owned));
            stage.loaded_packages.sort();
            stage.loaded_packages.dedup();
        }
        for owner in [
            MemoryOwner::DeclaredStubs,
            MemoryOwner::RemovedSymbols,
            MemoryOwner::SymbolGenerations,
            MemoryOwner::ContextPath,
            MemoryOwner::LoadedPackages,
        ] {
            stage.refresh_memory_owner(owner);
        }
        Ok(())
    }
}
