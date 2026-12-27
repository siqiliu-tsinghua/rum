//! Bulk rebuild for v1. Frozen rows carry their original
//! guards and dispatch position. No source-language assignment is involved.

use super::budget::{ALLOCATION, Budget, Phase};
use super::matcher::Compiler;
use super::materialize::Builder;
use super::rows::{Kind, Pending};
use super::validate::Checked;
use super::{Expr, Result, Session, Symbol};
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::{DownValue, MatcherNode, SubValue, SymbolDefinition, UpValue};
// Only a validated batch reaches this module. Field privacy prevents
// conversion of an arbitrary compiled matcher into a store token.
pub(in crate::runtime) struct FrozenDefinition {
    owner: Symbol,
    value: FrozenValue,
    delayed: bool,
    rhs: Expr,
    guards: Box<[Expr]>,
}

pub(in crate::runtime) enum FrozenValue {
    Own,
    Down(Rule, bool),
    Up(Rule),
    Sub(Rule),
}

pub(in crate::runtime) struct Rule {
    pub(in crate::runtime) lhs: Expr,
    pub(in crate::runtime) matcher: MatcherNode,
    pub(in crate::runtime) may_splice: bool,
}

impl FrozenDefinition {
    fn checked<const VERSION: u16>(
        stage: &Session,
        pending: Pending<'_>,
        symbols: &[Symbol],
        builder: &mut Builder,
        compiler: &mut Compiler,
        budget: &Budget<VERSION>,
    ) -> Result<Self> {
        let owner = *symbols
            .get(pending.owner)
            .ok_or("invalid definition owner")?;
        let capacity = pending.tokens.capacity();
        let mut tokens = pending.tokens.into_iter();
        let lhs = (pending.kind != Kind::Own)
            .then(|| builder.value(&mut tokens, symbols, budget))
            .transpose()?;
        let rhs = builder.value(&mut tokens, symbols, budget)?;
        let mut guards = budget.vec(pending.guards)?;
        for _ in 0..pending.guards {
            guards.push(builder.value(&mut tokens, symbols, budget)?);
        }
        budget.release_vec(tokens, capacity)?;
        let value = if let Some(lhs) = lhs {
            let normalized = super::normalize::changed(stage, &lhs, budget)?;
            let may_splice = budget.may_splice(&rhs)?;
            let ground = pending.kind == Kind::Down && guards.is_empty() && budget.ground(&lhs)?;
            let matcher =
                compiler.compile(&lhs, normalized.as_ref().unwrap_or(&lhs), &guards, budget)?;
            let rule = Rule {
                lhs,
                matcher,
                may_splice,
            };
            match pending.kind {
                Kind::Down => FrozenValue::Down(rule, ground),
                Kind::Up => FrozenValue::Up(rule),
                Kind::Sub => FrozenValue::Sub(rule),
                Kind::Own => return Err("unexpected own lhs"),
            }
        } else {
            FrozenValue::Own
        };
        Ok(Self {
            owner,
            value,
            delayed: pending.delayed,
            rhs,
            guards: guards.into_boxed_slice(),
        })
    }

    #[inline]
    pub(in crate::runtime) fn into_parts(self) -> (Symbol, FrozenValue, Expr, Box<[Expr]>, bool) {
        (self.owner, self.value, self.rhs, self.guards, self.delayed)
    }
}

// Several session proxies use the displayed key length. Compute it
// without rendering or re-walking the whole map.
#[inline]
pub(super) fn displayed(owner: Symbol) -> usize {
    if owner.is_global() || owner.is_system() {
        owner.name().len()
    } else {
        owner.context().len() + owner.name().len()
    }
}

#[inline]
pub(super) fn definition_slot(stage: &mut Session, owner: Symbol) -> &mut SymbolDefinition {
    if !stage.definitions.contains_key(&owner) {
        stage.charge_memory_owner(
            MemoryOwner::Definitions,
            size_of::<SymbolDefinition>() + displayed(owner),
        );
    }
    stage.definitions.entry(owner).or_default()
}

fn reserve<T, const VERSION: u16>(
    values: &mut Vec<T>,
    n: usize,
    budget: &Budget<VERSION>,
) -> Result<()> {
    budget.slots::<T>(n)?;
    values.try_reserve_exact(n).map_err(|_| ALLOCATION)
}

pub(super) fn definitions<const VERSION: u16>(
    stage: &mut Session,
    checked: Checked<'_>,
    symbols: &[Symbol],
    budget: &Budget<VERSION>,
) -> Result<()> {
    let mut builder = Builder::default();
    let mut compiler = Compiler::default();
    let mut rows = checked.into_rows().into_iter();
    while let Some(row) = rows.as_slice().first() {
        budget.poll(Phase::DefinitionInstall)?;
        let mut count = 0;
        for next in rows.as_slice() {
            budget.poll(Phase::DefinitionInstall)?;
            if (next.owner, next.kind) != (row.owner, row.kind) {
                break;
            }
            count += 1;
        }
        let owner = symbols[row.owner];
        let definition = definition_slot(stage, owner);
        match row.kind {
            Kind::Own => (),
            Kind::Down => reserve(&mut definition.down_values, count, budget)?,
            Kind::Up => reserve(&mut definition.up_values, count, budget)?,
            Kind::Sub => reserve(&mut definition.sub_values, count, budget)?,
        }
        let shell = match row.kind {
            Kind::Own => 0,
            Kind::Down => size_of::<DownValue>(),
            Kind::Up => size_of::<UpValue>(),
            Kind::Sub => size_of::<SubValue>(),
        };
        for pending in rows.by_ref().take(count) {
            budget.poll(Phase::DefinitionInstall)?;
            let row = FrozenDefinition::checked(
                stage,
                pending,
                symbols,
                &mut builder,
                &mut compiler,
                budget,
            )?;
            stage.store_frozen_definition(row);
            let charge = builder
                .take_charge()
                .checked_add(shell)
                .ok_or(super::budget::MEMORY)?;
            stage.charge_memory_owner(MemoryOwner::Definitions, charge);
            budget.check_running(stage)?;
        }
    }
    metadata(stage, budget)
}

fn metadata<const VERSION: u16>(stage: &mut Session, budget: &Budget<VERSION>) -> Result<()> {
    let mut prior = 0usize;
    let mut rebuilt = 0usize;
    stage.has_up_value_definitions = false;
    for (owner, definition) in &mut stage.definitions {
        prior = prior
            .checked_add(definition.down_value_dispatch_memory_proxy_bytes())
            .ok_or(super::budget::MEMORY)?;
        definition.rebuild_snapshot_dispatch(owner, budget)?;
        rebuilt = rebuilt
            .checked_add(definition.down_value_dispatch_memory_proxy_bytes())
            .ok_or(super::budget::MEMORY)?;
        stage.has_up_value_definitions |= !definition.up_values.is_empty();
    }
    stage.release_memory_owner(MemoryOwner::Definitions, prior);
    stage.charge_memory_owner(MemoryOwner::Definitions, rebuilt);
    budget.check_running(stage)?;
    budget.poll(Phase::Metadata)?;
    // A single owner can have many tags. Reserve by distinct keys of
    // the derived table, including any pre-existing target templates.
    let mut count = 0;
    let mut previous = None;
    for key in stage.message_definitions.keys() {
        budget.poll(Phase::Metadata)?;
        if previous != Some(key.symbol) {
            count += 1;
            previous = Some(key.symbol);
        }
    }
    if count > stage.message_symbol_counts.capacity() {
        budget.table::<(Symbol, u32)>(count)?;
    }
    stage.message_symbol_counts.clear();
    stage
        .message_symbol_counts
        .try_reserve(count)
        .map_err(|_| ALLOCATION)?;
    for key in stage.message_definitions.keys() {
        budget.poll(Phase::Metadata)?;
        let n = stage.message_symbol_counts.entry(key.symbol).or_default();
        *n = n.checked_add(1).ok_or("message count overflow")?;
    }
    stage.refresh_memory_owner(MemoryOwner::MessageSymbolCounts);
    budget.poll(Phase::Metadata)
}
