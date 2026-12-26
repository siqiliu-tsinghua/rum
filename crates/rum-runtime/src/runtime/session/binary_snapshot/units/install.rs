//! Materialize registrations without entering DefinePackage. Account for
//! the same occurrences as render_source_unit_memory_proxy_bytes during
//! the polled rebuild, including vector capacity and the private keys.

use super::super::{
    budget::{ALLOCATION, MEMORY},
    materialize::Builder,
};
use super::{AttributeSet, Budget, Phase, Result, Session, SourceUnit, Symbol, Units};
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::collections::BTreeMap;

impl Units<'_> {
    pub(in crate::runtime::session::binary_snapshot) fn reserve(
        &self,
        stage: &mut Session,
        budget: &Budget,
    ) -> Result<()> {
        if self.records.is_empty() {
            return Ok(());
        }
        budget.poll(Phase::UnitInstall)?;
        let count = self.records.len();
        stage
            .next_source_unit_epoch
            .checked_add(count as u64)
            .ok_or("sealed unit epoch exhausted")?;
        let additional = self.attributes.len();
        let required = stage
            .attributes
            .len()
            .checked_add(additional)
            .ok_or(MEMORY)?;
        if required > stage.attributes.capacity() {
            budget.table::<(Symbol, AttributeSet)>(required)?;
        }
        stage
            .attributes
            .try_reserve(additional)
            .map_err(|_| ALLOCATION)?;
        let records = budget.vec::<SourceUnit>(count)?;
        stage.release_memory_owner(
            MemoryOwner::SealedUnits,
            stage.sealed_units.capacity() * size_of::<SourceUnit>(),
        );
        stage.sealed_units = records;
        stage.charge_memory_owner(
            MemoryOwner::SealedUnits,
            stage.sealed_units.capacity() * size_of::<SourceUnit>(),
        );
        budget.check_running(stage)
    }

    pub(in crate::runtime::session::binary_snapshot) fn install(
        self,
        stage: &mut Session,
        symbols: &[Symbol],
        budget: &Budget,
    ) -> Result<()> {
        for (i, attributes) in self.attributes {
            budget.poll(Phase::UnitInstall)?;
            let symbol = symbols[i];
            if stage.attributes.insert(symbol, attributes).is_some() {
                return Err("sealed attribute collision");
            }
            stage.charge_memory_owner(MemoryOwner::Attributes, spelling(symbol));
            budget.check_running(stage)?;
        }
        let mut builder = Builder::default();
        for unit in self.records {
            budget.poll(Phase::UnitInstall)?;
            let package_context = budget.text(unit.context)?;
            let mut held = package_context.capacity();
            let public = tier(unit.public, symbols, &mut held, budget)?;
            let package_scope = tier(unit.scope, symbols, &mut held, budget)?;
            let mut private_index = BTreeMap::new();
            if !unit.private.is_empty() {
                // BTreeMap has no reserve API. Include the small root and
                // space for half-full nodes, child pointers and headers.
                budget.slots::<(String, Symbol, usize)>((unit.private.len() * 3).max(12))?;
            }
            for i in unit.private {
                budget.poll(Phase::UnitInstall)?;
                let symbol = symbols[i];
                let name = budget.text(symbol.name())?;
                held = held
                    .checked_add(size_of::<(String, Symbol)>() + name.capacity() + spelling(symbol))
                    .ok_or(MEMORY)?;
                private_index.insert(name, symbol);
            }
            let capacity = unit.wrapper.capacity();
            let mut tokens = unit.wrapper.into_iter();
            let held_wrapper = builder.value(&mut tokens, symbols, budget)?;
            budget.release_vec(tokens, capacity)?;
            held = held.checked_add(builder.take_charge()).ok_or(MEMORY)?;
            budget.poll(Phase::UnitInstall)?;
            stage.next_source_unit_epoch += 1;
            stage.sealed_units.push(SourceUnit {
                package_context,
                held_wrapper,
                epoch: stage.next_source_unit_epoch,
                public,
                package_scope,
                private_index,
            });
            stage.charge_memory_owner(MemoryOwner::SealedUnits, held);
            budget.check_running(stage)?;
        }
        Ok(())
    }
}

fn spelling(s: Symbol) -> usize {
    s.context().len() + s.name().len()
}

fn tier(
    links: Vec<usize>,
    symbols: &[Symbol],
    held: &mut usize,
    budget: &Budget,
) -> Result<Vec<Symbol>> {
    let mut tier = budget.vec(links.len())?;
    *held = held
        .checked_add(tier.capacity() * size_of::<Symbol>())
        .ok_or(MEMORY)?;
    for i in links {
        budget.poll(Phase::UnitInstall)?;
        let symbol = symbols[i];
        *held = held.checked_add(spelling(symbol)).ok_or(MEMORY)?;
        tier.push(symbol);
    }
    Ok(tier)
}
