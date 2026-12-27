//! Bulk load validated, frozen metadata before compiling any matcher.
//! Keep the one revision established by restore. Charge each occurrence in
//! the materializer, including the vector capacity and displayed key sizes.

use super::super::{
    budget::{ALLOCATION, MEMORY},
    install::displayed,
    materialize::Builder,
};
use super::{Attached, AttributeSet, Budget, Index, Phase, Result, Session, Symbol};
use crate::runtime::{
    Expr, MessageDefinition, MessageNameKey,
    debug_tools::resources::MemoryOwner,
    options::{SymbolOptionEntry, SymbolOptions},
};

// BTreeMap has no reserve API. Include the initial root and allowance for
// internal pointers and half-full nodes, as for the namespace tables.
fn tree<K, V, const VERSION: u16>(n: usize, budget: &Budget<VERSION>) -> Result<()> {
    if n != 0 {
        budget.slots::<(K, V, usize)>(n.checked_mul(3).ok_or(MEMORY)?.max(12))?;
    }
    Ok(())
}

impl Attached<'_> {
    pub(in crate::runtime::session::binary_snapshot) fn check_target<const VERSION: u16>(
        &self,
        stage: &Session,
        index: &Index<'_>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        // Staging may supply unrelated metadata. Never merge two owners'
        // tables or silently overwrite the target's pre-existing entries.
        for s in stage
            .attributes
            .keys()
            .chain(stage.options.keys())
            .chain(stage.syntax_information.keys())
            .chain(stage.message_definitions.keys().map(|k| &k.symbol))
        {
            budget.poll(Phase::Attached)?;
            if index.existing(s)?.is_some_and(|i| self.contains(i)) {
                return Err("target metadata collision");
            }
        }
        Ok(())
    }

    pub(in crate::runtime::session::binary_snapshot) fn reserve<const VERSION: u16>(
        &self,
        stage: &mut Session,
        private: usize,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        let mut attrs = private;
        let mut options = 0;
        let mut syntax = 0;
        let mut messages = 0usize;
        for r in &self.0 {
            budget.poll(Phase::AttachedInstall)?;
            attrs += usize::from(!r.attributes.is_empty());
            options += usize::from(!r.options.is_empty());
            syntax += usize::from(r.syntax);
            messages = messages.checked_add(r.messages.len()).ok_or(MEMORY)?;
        }
        let required = stage.attributes.len().checked_add(attrs).ok_or(MEMORY)?;
        if required > stage.attributes.capacity() {
            budget.table::<(Symbol, AttributeSet)>(required)?;
        }
        stage
            .attributes
            .try_reserve(attrs)
            .map_err(|_| ALLOCATION)?;
        tree::<Symbol, SymbolOptions, VERSION>(options, budget)?;
        tree::<Symbol, Expr, VERSION>(syntax, budget)?;
        tree::<MessageNameKey, MessageDefinition, VERSION>(messages, budget)
    }

    pub(in crate::runtime::session::binary_snapshot) fn install<const VERSION: u16>(
        self,
        stage: &mut Session,
        symbols: &[Symbol],
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        let mut builder = Builder::default();
        for row in self.0 {
            budget.poll(Phase::AttachedInstall)?;
            let owner = symbols[row.owner];
            let key = displayed(owner);
            if !row.attributes.is_empty() {
                stage.attributes.insert(owner, row.attributes);
                stage.charge_memory_owner(MemoryOwner::Attributes, key);
            }

            let capacity = row.tokens.capacity();
            let mut tokens = row.tokens.into_iter();
            if !row.options.is_empty() {
                let entries = row.options.into_iter().map(|(name, delayed)| {
                    budget.poll(Phase::AttachedInstall)?;
                    let name = symbols[name];
                    let value = builder.value(&mut tokens, symbols, budget)?;
                    let held = displayed(name)
                        .checked_add(builder.take_charge())
                        .ok_or(MEMORY)?;
                    stage.charge_memory_owner(MemoryOwner::Options, held);
                    budget.check_running(stage)?;
                    Ok((name, value, delayed))
                });
                let options = SymbolOptions::from_snapshot(entries, budget)?;
                let held = key
                    + size_of::<SymbolOptions>()
                    + options.capacity() * size_of::<SymbolOptionEntry>();
                stage.options.insert(owner, options);
                stage.charge_memory_owner(MemoryOwner::Options, held);
            }
            if row.syntax {
                budget.poll(Phase::AttachedInstall)?;
                let syntax = builder.value(&mut tokens, symbols, budget)?;
                let held = key.checked_add(builder.take_charge()).ok_or(MEMORY)?;
                stage.syntax_information.insert(owner, syntax);
                stage.charge_memory_owner(MemoryOwner::SyntaxInformation, held);
            }
            budget.check_running(stage)?;
            for message in row.messages {
                budget.poll(Phase::AttachedInstall)?;
                let tag = budget.text(message.tag)?;
                let mut value = || builder.value(&mut tokens, symbols, budget);
                let template = MessageDefinition {
                    immediate: message.immediate.then(&mut value).transpose()?,
                    delayed: message.delayed.then(value).transpose()?,
                };
                let held = (key + tag.len())
                    .checked_add(builder.take_charge())
                    .ok_or(MEMORY)?;
                stage
                    .message_definitions
                    .insert(MessageNameKey { symbol: owner, tag }, template);
                stage.charge_memory_owner(MemoryOwner::MessageDefinitions, held);
                budget.check_running(stage)?;
            }
            budget.release_vec(tokens, capacity)?;
        }
        Ok(())
    }
}
