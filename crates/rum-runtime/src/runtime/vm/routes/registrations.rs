//! The host retains its trusted installer's registrations outside the image.
//! A merged spec alone loses the distinction between a supplied handler
//! and one inherited by a metadata overlay. Keep that decision alongside
//! the spec, without transferring any machine, request or cache state.

use super::{Bindings, BuiltinSpec, Grant, Session, Symbol};
use crate::runtime::{
    AttributeSet, RuntimeCacheHasher,
    accounting_mode::AccountingBuiltinFn,
    debug_tools::resources::MemoryOwner,
    options::OptionReentryDeclaration,
    vm::{feedback, loops, prepared, reconstruct},
};
use std::{any::TypeId, collections::HashMap, hash::BuildHasherDefault};

struct Registration {
    symbol: Symbol,
    spec: BuiltinSpec,
    grant: Grant,
    fallback_attributes: Option<AttributeSet>,
}

#[doc(hidden)]
pub struct BuiltinRegistrations {
    catalog: Vec<BuiltinSpec>,
    entries: Vec<Registration>,
    feedback: Option<feedback::Driver>,
    association: Option<prepared::AssociationDriver>,
    array_plan: Option<reconstruct::ArrayPlan>,
    library: Option<reconstruct::library::Driver>,
    iterator_preflight: Option<loops::Preflight>,
    adapters: Vec<(Symbol, AccountingBuiltinFn)>,
    option_reentries: Vec<TypeId>,
    option_domain: &'static [OptionReentryDeclaration],
    system_values: Result<system_values::SystemValues, &'static str>,
}

mod system_values;

type RegistrationSlots = HashMap<u32, usize, BuildHasherDefault<RuntimeCacheHasher>>;

impl Bindings {
    // Build the reverse index only for installer capture and replay. The
    // VM writes the interned id on registration, and generation zero marks
    // an unused slot even when the symbol's id is zero.
    fn registration_slots<const VERSION: u16>(&self) -> RegistrationSlots {
        let mut slots =
            RegistrationSlots::with_capacity_and_hasher(self.slots.len(), Default::default());
        for (slot, binding) in self.slots.iter().enumerate() {
            if binding.generation != 0 {
                slots.insert(binding.id, slot);
            }
        }
        slots
    }
}

// Keep the concrete bridge signatures. The downstream crate instantiates the private
// workers and their helpers so unused restore code stays out of kernel CGUs.
impl BuiltinRegistrations {
    /// Capture only registrations, after the host's last installer has run.
    /// The target's optional core normally supplies the catalog. A host
    /// that disables it can still register a catalog through its installer.
    #[doc(hidden)]
    #[cold]
    #[inline]
    pub fn capture(source: &Session, automatic_core: bool) -> Self {
        Self::capture_version::<1>(source, automatic_core)
    }

    fn capture_version<const VERSION: u16>(source: &Session, automatic_core: bool) -> Self {
        let mut catalog = Vec::new();
        let bindings = &source.engine.debug.bindings;
        let slots = bindings.registration_slots::<VERSION>();
        let mut entries = Vec::new();
        for (&symbol, &spec) in &source.builtins {
            // Attestation removes non-VM catalog handlers from the
            // sparse table. Replay those only as catalog entries too.
            let grant = match slots.get(&symbol.interned_id()) {
                Some(&slot) => bindings.slots[slot].grant,
                None => Grant::Catalog,
            };
            if grant == Grant::Catalog {
                if !automatic_core {
                    catalog.push(spec);
                }
                continue;
            }
            // An empty mask leaves the previous registration's attributes
            // in place. Keep that fallback outside the final spec.
            let fallback_attributes = if spec.attributes.is_empty() {
                source.attributes.get(&symbol).copied()
            } else {
                None
            };
            entries.push(Registration {
                symbol,
                spec,
                grant,
                fallback_attributes,
            });
        }
        Self {
            catalog,
            entries,
            feedback: source.engine.feedback,
            association: source.engine.association,
            array_plan: source.engine.array_plan,
            library: source.engine.library,
            iterator_preflight: source.engine.iterator_preflight,
            adapters: match &source.accounting_route {
                Some(route) => route.adapters.clone(),
                None => Vec::new(),
            },
            option_reentries: source.registered_option_reentry_ids().to_vec(),
            option_domain: source.certified_option_reentry_domain(),
            system_values: system_values::SystemValues::capture::<VERSION>(source),
        }
    }

    /// Reinstall on a fresh stage with the same core selection. Registration
    /// builds fresh epochs, charges and caches. No installer code runs here.
    #[doc(hidden)]
    #[cold]
    #[inline]
    pub fn apply(&self, stage: &mut Session) -> Result<(), &'static str> {
        // Even an empty replay can omit every catalog row.
        stage.clear_stock_extract();
        self.apply_version::<1>(stage)
    }

    fn apply_version<const VERSION: u16>(&self, stage: &mut Session) -> Result<(), &'static str> {
        // Only the installer can contribute catalog rows. Bind them before
        // overrides so no extension can inherit an instruction grant.
        if !self.catalog.is_empty() {
            let since = stage.engine.generation();
            for &spec in &self.catalog {
                stage.register_builtin(spec);
            }
            stage.bind_vm_catalog(since);
        }
        if let Some(driver) = self.feedback {
            stage.install_vm_feedback_driver(driver);
        }
        if let Some(driver) = self.association {
            stage.install_vm_association_driver(driver);
        }
        if let Some(plan) = self.array_plan {
            stage.install_vm_array_plan(plan);
        }
        if let Some(driver) = self.library {
            stage.install_vm_cursor_driver(driver);
        }
        if let Some(check) = self.iterator_preflight {
            stage.install_vm_iterator_preflight(check);
        }
        for &Registration {
            symbol,
            spec,
            fallback_attributes,
            ..
        } in &self.entries
        {
            // An empty mask leaves the prior attributes intact. Invalidate
            // their cache here and let registration bump the evaluation epoch.
            if let Some(attrs) = fallback_attributes {
                stage.attributes.insert(symbol, attrs);
                stage.invalidate_attribute_sets();
            }
            stage.register_builtin(spec);
        }
        // Sparse insertions may move earlier slots. Restore the recorded
        // grants once all specs are installed and the slots are stable.
        if !self.entries.is_empty() {
            let bindings = &mut stage.engine.debug.bindings;
            let slots = bindings.registration_slots::<VERSION>();
            for &Registration { symbol, grant, .. } in &self.entries {
                let &slot = slots
                    .get(&symbol.interned_id())
                    .ok_or("missing builtin registration")?;
                bindings.slots[slot].grant = grant;
            }
        }
        if !self.adapters.is_empty()
            || !self.option_reentries.is_empty()
            || !self.option_domain.is_empty()
        {
            stage.install_option_reentry_domain(self.option_domain);
            let route = stage.accounting_route.get_or_insert_with(Default::default);
            route.adapters.clone_from(&self.adapters);
            route.option_reentries.clone_from(&self.option_reentries);
            stage.refresh_memory_owner(MemoryOwner::AccountingRoute);
        }
        match &self.system_values {
            Ok(values) => values.apply::<VERSION>(stage),
            Err(reason) => Err(reason),
        }
    }
}
