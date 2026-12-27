//! Namespace links are sorted by role, then symbol index. A removal or GC
//! marker is meaningful only for a symbol already reachable in the image.

mod validation;

use super::budget::{ALLOCATION, Budget, Phase};
use super::symbols::has_sealed_marker;
use super::symbols::{Index, Key, key};
use super::wire::{Section, Writer};
use super::{Result, Session, Symbol};
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::collections::{BTreeSet, HashSet};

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

#[inline]
pub(super) fn collect<'a>(session: &'a Session, symbols: &mut BTreeSet<Key<'a>>) {
    for ((context, name), &generation) in &session.symbol_generations {
        symbols.insert((context, name, generation));
    }
    symbols.extend(session.declared_stubs.iter().map(key));
    for (symbol, definition) in &session.definitions {
        if definition.is_empty() && !has_sealed_marker(symbol) {
            symbols.insert(key(symbol));
        }
    }
}

#[inline]
fn covers(prefix: &str, contexts: &[&str]) -> bool {
    !prefix.ends_with("`Private`")
        && contexts
            .get(contexts.partition_point(|&ctx| ctx < prefix))
            .is_some_and(|ctx| ctx.starts_with(prefix))
}

impl<'a> Namespace<'a> {
    pub(super) fn capture<const VERSION: u16>(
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
            if definition.is_empty() && !has_sealed_marker(s) {
                result.links[EMPTY].push(index.index(key(s))?);
            }
        }
        for s in &session.removed_symbols {
            if has_sealed_marker(s) {
                continue;
            }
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
        let contexts = result.contexts::<VERSION>(index, owners.iter().copied(), None)?;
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

    fn contexts<'b, const VERSION: u16>(
        &self,
        index: &Index<'b>,
        owners: impl ExactSizeIterator<Item = bool>,
        budget: Option<&Budget<VERSION>>,
    ) -> Result<Vec<&'b str>> {
        let mut contexts = Vec::new();
        if let Some(budget) = budget {
            budget.slots::<&str>(owners.len())?;
        }
        contexts
            .try_reserve_exact(owners.len())
            .map_err(|_| ALLOCATION)?;
        for (i, owner) in owners.enumerate() {
            if let Some(budget) = budget {
                budget.poll(Phase::Validate)?;
            }
            if owner || self.links[EMPTY].binary_search(&i).is_ok() {
                contexts.push(index.get(i)?.0);
            }
        }
        Ok(contexts)
    }

    pub(super) fn write<const VERSION: u16>(&self, out: &mut Writer<'_, VERSION>) -> Result<()> {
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

    pub(super) fn read<const VERSION: u16>(
        Section { count, mut data }: Section<'a, VERSION>,
        budget: &Budget<VERSION>,
    ) -> Result<Self> {
        let mut result = Self::default();
        let mut last = None;
        for _ in 0..count {
            budget.poll(Phase::Namespace)?;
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
                    budget.push(group, i)?;
                }
                HIGH if last != Some(HIGH) => result.high = data.counter()?,
                PACKAGE if last.is_some_and(|previous| previous >= HIGH) => {
                    let prefix = data.text()?;
                    if result.packages.last().is_some_and(|&prev| prev >= prefix) {
                        return Err("unsorted or duplicate package");
                    }
                    budget.push(&mut result.packages, prefix)?;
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

    pub(super) fn install<const VERSION: u16>(
        self,
        stage: &mut Session,
        symbols: &[Symbol],
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        budget.poll(Phase::NamespaceInstall)?;
        // BTreeMap grows by fixed-size nodes, with no reserve API.
        // Allow for the initial empty slots and subsequent half-full nodes.
        let active = self.links[ACTIVE].len();
        if active != 0 {
            budget.slots::<((String, String), u64, usize)>((active * 3).max(12))?;
        }
        for &i in &self.links[ACTIVE] {
            budget.poll(Phase::NamespaceInstall)?;
            let s = symbols[i];
            stage.symbol_generations.insert(
                (budget.text(s.context())?, budget.text(s.name())?),
                s.identity().ok_or("missing generation")?,
            );
        }
        for &i in &self.links[EMPTY] {
            budget.poll(Phase::NamespaceInstall)?;
            super::install::definition_slot(stage, symbols[i]);
        }
        for (tag, table) in [
            (STUB, &mut stage.declared_stubs),
            (REMOVED, &mut stage.removed_symbols),
        ] {
            let links = &self.links[tag];
            budget.table::<Symbol>(links.len())?;
            table.try_reserve(links.len()).map_err(|_| ALLOCATION)?;
            for &i in links {
                budget.poll(Phase::NamespaceInstall)?;
                table.insert(symbols[i]);
            }
        }
        let mut candidates = HashSet::new();
        budget.table::<Symbol>(self.links[GC].len())?;
        candidates
            .try_reserve(self.links[GC].len())
            .map_err(|_| ALLOCATION)?;
        for &i in &self.links[GC] {
            budget.poll(Phase::NamespaceInstall)?;
            candidates.insert(symbols[i]);
        }
        stage.install_gc_candidate_gensyms(candidates);
        stage.next_generated_symbol_id = self.high;
        if !self.packages.is_empty() {
            self.install_packages(stage, budget)?;
        }
        for owner in [
            MemoryOwner::DeclaredStubs,
            MemoryOwner::RemovedSymbols,
            MemoryOwner::SymbolGenerations,
            MemoryOwner::ContextPath,
            MemoryOwner::LoadedPackages,
        ] {
            budget.poll(Phase::NamespaceInstall)?;
            stage.refresh_memory_owner(owner);
        }
        Ok(())
    }

    fn install_packages<const VERSION: u16>(
        &self,
        stage: &mut Session,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        let mut path = budget.vec(self.packages.len() + stage.context_path.len())?;
        let mut packages = budget.vec(self.packages.len() + stage.loaded_packages.len())?;
        // Only the trusted baseline can be unsorted. Merge the already
        // sorted wire records without a second allocation or a large sort.
        stage.loaded_packages.sort_unstable();
        stage.loaded_packages.dedup();
        let mut old = std::mem::take(&mut stage.loaded_packages)
            .into_iter()
            .peekable();
        for &prefix in &self.packages {
            budget.poll(Phase::NamespaceInstall)?;
            path.push(budget.text(prefix)?);
            while old.peek().is_some_and(|p| p.as_str() < prefix) {
                budget.poll(Phase::NamespaceInstall)?;
                packages.push(old.next().ok_or("missing loaded package")?);
            }
            if !old.peek().is_some_and(|p| p == prefix) {
                packages.push(budget.text(prefix)?);
            }
        }
        for p in old {
            budget.poll(Phase::NamespaceInstall)?;
            packages.push(p);
        }
        for ctx in std::mem::take(&mut stage.context_path) {
            budget.poll(Phase::NamespaceInstall)?;
            if self.packages.binary_search(&ctx.as_str()).is_err() {
                path.push(ctx);
            }
        }
        stage.context_path = path;
        stage.loaded_packages = packages;
        Ok(())
    }
}
