//! Explicit accounting route with maintained Session owners and total.
//! Observation walks every owner; armed checkpoints read the maintained total.
//!
//! A legacy BuiltinFn cannot receive a typed mode. Only registrations through
//! register_accounting_builtin receive AccountingContext. An ordinary Build
//! can also select the kernel's restricted Extract after companion lookup. Recursive
//! legacy Session entries reselect a mode from this Session's active limit;
//! the cost of those selectors is part of the unarmed acceptance gate.

use super::*;
use crate::runtime::vm::guest::BuildProof;
use std::mem::size_of;
use std::sync::atomic::Ordering;

mod bridge;
mod continuation;
mod counter;
pub(crate) mod cursor;
#[cfg(test)]
mod extract;
mod frozen;
mod lease;
pub(in crate::runtime) mod options;
mod report;
mod retained;
pub(in crate::runtime) mod rule;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod tests;

pub use bridge::{CallbackFailure, CallbackValue};
pub use cursor::RetainedCursorTurn;
// The occurrence schema is the only non-test consumer, and it is itself
// test-gated.
#[cfg(test)]
pub(in crate::runtime) use cursor::CursorSlot;
pub use frozen::{FrozenValues, RetentionContinuation};
pub(in crate::runtime) use lease::Mode;
pub(in crate::runtime) use lease::RetentionLedger;
pub use lease::{RetentionLease, RetentionMode, RetentionSnapshot};
pub use options::RetainedOptions;
pub(in crate::runtime) use report::ActiveReport;
pub(in crate::runtime) use retained::ActivePrefix;
pub use retained::{RetainedResult, RetainedValues, RetentionContext};

pub use counter::Unarmed;
pub(in crate::runtime) use counter::{AccountingMode, Counter};
pub use counter::{AccountingShadow, AccountingSnapshot};
// Independent test companion. Registering it withdraws stock origin.
#[cfg(test)]
pub(in crate::runtime) use extract::eval_accounted_extract;

/// Additive companion to BuiltinFn. The existing spec and handler are unchanged.
pub type AccountingBuiltinFn =
    fn(&mut AccountingContext<'_>, &Expr, &SharedArgs) -> Result<Expr, EvalError>;

pub(in crate::runtime) struct AccountingRoute {
    pub(in crate::runtime) retention: Option<std::sync::Arc<RetentionLedger>>,
    pub(in crate::runtime) prefixes: Vec<ActivePrefix>,
    // Keep the stock route in its 1 KiB size class. The slice is empty
    // until a saved driver runs, and all its slots (vacant or live) count.
    pub(in crate::runtime) cursors: Box<[cursor::CursorSlot]>,
    pub(in crate::runtime) option_reentries: Vec<std::any::TypeId>,
    pub(in crate::runtime) option_domain:
        &'static [crate::runtime::options::OptionReentryDeclaration],
    pub(in crate::runtime) option_domain_generation: u64,
    pub(in crate::runtime) adapters: Vec<(Symbol, AccountingBuiltinFn)>,
    pub(in crate::runtime) shadow: Option<AccountingShadow>,
    // None means arithmetic invalidity, never inferred freshness. Rebuilt on arm.
    pub(in crate::runtime) evaluation_stack_bytes: Option<usize>,
    pub(in crate::runtime) owner_bytes: [Option<usize>; 54],
    pub(in crate::runtime) total_bytes: Option<usize>,
}

impl Default for AccountingRoute {
    fn default() -> Self {
        Self {
            retention: None,
            prefixes: Vec::new(),
            cursors: Box::default(),
            option_reentries: Vec::new(),
            option_domain: &[],
            option_domain_generation: 0,
            adapters: Vec::new(),
            shadow: None,
            evaluation_stack_bytes: None,
            owner_bytes: [None; 54],
            total_bytes: None,
        }
    }
}

impl AccountingRoute {
    pub(in crate::runtime) fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(
                self.active_reports()
                    .count()
                    .saturating_mul(size_of::<ActiveReport>()),
            )
            .saturating_add(
                self.prefixes
                    .capacity()
                    .saturating_mul(size_of::<ActivePrefix>()),
            )
            .saturating_add(
                self.cursors
                    .len()
                    .saturating_mul(size_of::<cursor::CursorSlot>()),
            )
            .saturating_add(
                self.option_reentries
                    .capacity()
                    .saturating_mul(size_of::<std::any::TypeId>()),
            )
            .saturating_add(
                self.retention
                    .as_ref()
                    .map_or(0, |_| size_of::<RetentionLedger>() + 2 * size_of::<usize>()),
            )
            .saturating_add(
                self.adapters
                    .capacity()
                    .saturating_mul(size_of::<(Symbol, AccountingBuiltinFn)>()),
            )
            .saturating_add(
                self.adapters
                    .iter()
                    .map(|(symbol, _)| symbol.to_string().len())
                    .sum::<usize>(),
            )
            .saturating_add(
                self.shadow
                    .as_ref()
                    .map_or(0, |_| size_of::<Counter>() + 2 * size_of::<usize>()),
            )
    }
}

/// Armed extension adapter. The callback receives the mode explicitly, and its
/// guest calls and named continuations retain the same session-owned handle.
/// Armed checkpoints use the maintained total; cold entry walks all owners.
pub struct AccountingContext<'a> {
    session: &'a mut Session,
    shadow: AccountingShadow,
}

impl AccountingContext<'_> {
    /// Cold reconstruction can populate the empty ledger through the same
    /// maintained owners used by mutations. No guest or request entry runs.
    #[inline]
    pub(in crate::runtime) fn arm_stage(self) -> Option<()> {
        use crate::runtime::debug_tools::resources::MemoryOwner;

        self.shadow.0.arms.fetch_add(1, Ordering::Relaxed);
        let session = self.session;
        let route = session.accounting_route.as_mut()?;
        route.owner_bytes.fill(Some(0));
        route.total_bytes = Some(size_of::<Session>());
        for owner in MemoryOwner::ALL {
            session.refresh_memory_owner(owner);
        }
        let route = session.accounting_route.as_mut()?;
        // The stack uses its own slot outside the ordinary owner deltas.
        route.evaluation_stack_bytes =
            route.owner_bytes[MemoryOwner::EvaluationStack as usize].take();
        Some(())
    }

    pub fn evaluate(&mut self, expr: Expr) -> Result<Expr, EvalError> {
        // Restore the explicit frame/callback token at this legacy Session entry.
        // No global, TLS, or expression-pointer lookup participates in routing.
        self.session
            .accounting_route
            .as_mut()
            .expect("armed route")
            .shadow = Some(self.shadow.clone());
        self.session.evaluate(expr)
    }

    pub fn shadow(&self) -> AccountingShadow {
        self.shadow.clone()
    }

    /// Representative host mutation. The bare Session method remains supported
    /// and maintains the same owner ledger; this adapter also records a shadow event.
    pub fn install_system_own_value(&mut self, name: &str, value: Expr) {
        self.shadow.0.host_mutations.fetch_add(1, Ordering::Relaxed);
        self.session.install_system_own_value(name, value);
    }

    /// The single pilot's guest-evaluation and continuation boundary.
    pub fn compound_expression(&mut self, args: &SharedArgs) -> Result<Expr, EvalError> {
        self.compound_from(args, 0)
    }
}

/// Only the armed selector can pass this token to the kernel. Its test
/// companion can exercise the body independently but has no Build proof.
pub(in crate::runtime) struct ExtractSelection(());

impl Session {
    /// Register an explicit armed companion alongside an ordinary public spec.
    /// Unarmed evaluation calls spec.handler unchanged. Armed evaluation calls
    /// the companion. A later register_builtin for this name removes it and
    /// returns that registration to the legacy adapter. The historical shadow
    /// counter name `walker_fallbacks` counts these calls, not session walks.
    pub fn register_accounting_builtin(&mut self, spec: BuiltinSpec, handler: AccountingBuiltinFn) {
        self.register_builtin(spec);
        self.accounting_route
            .get_or_insert_with(Default::default)
            .adapters
            .push((Symbol::system(spec.name), handler));
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::AccountingRoute,
        );
    }

    /// Returns the last shadow observation, including after a local limit exits.
    pub fn accounting_shadow(&self) -> Option<AccountingShadow> {
        self.accounting_route.as_ref()?.shadow.clone()
    }

    /// Explicit host entry, also valid while an armed request is suspended.
    /// None means no active memory limit. Legacy host mutation remains supported
    /// by the owner ledger and is outside this representative shadow coverage.
    pub fn accounting_context(&mut self) -> Option<AccountingContext<'_>> {
        self.current_memory_limit?;
        let shadow = self.ensure_accounting_shadow();
        Some(AccountingContext {
            session: self,
            shadow,
        })
    }

    pub(in crate::runtime) fn ensure_accounting_shadow(&mut self) -> AccountingShadow {
        let absent = self
            .accounting_route
            .as_ref()
            .is_none_or(|route| route.shadow.is_none());
        let shadow = self
            .accounting_route
            .get_or_insert_with(Default::default)
            .shadow
            .get_or_insert_with(AccountingShadow::default)
            .clone();
        if absent {
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::AccountingRoute,
            );
        }
        shadow
    }

    pub(in crate::runtime) fn note_accounting_arm(&mut self) {
        self.ensure_accounting_shadow()
            .0
            .arms
            .fetch_add(1, Ordering::Relaxed);
        self.initialize_accounted_session_memory();
        self.charge_retained_cursor_entries_on_arm();
    }

    #[inline]
    fn accounting_adapter(&self, symbol: &Symbol) -> Option<AccountingBuiltinFn> {
        self.accounting_route
            .as_ref()?
            .adapters
            .iter()
            .find(|(registered, _)| registered == symbol)
            .map(|(_, handler)| *handler)
    }

    // The callback borrows its context on this armed dispatch frame.
    #[inline(always)]
    fn invoke_accounting_adapter(
        &mut self,
        handler: AccountingBuiltinFn,
        shadow: AccountingShadow,
        head: &Expr,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        shadow.0.callbacks.fetch_add(1, Ordering::Relaxed);
        handler(
            &mut AccountingContext {
                session: self,
                shadow,
            },
            head,
            args,
        )
    }

    #[cold]
    pub(in crate::runtime) fn run_accounting_builtin(
        &mut self,
        legacy: BuiltinFn,
        head: &Expr,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        let shadow = self.ensure_accounting_shadow();
        if let Some(handler) = expr_as_symbol(head).and_then(|s| self.accounting_adapter(s)) {
            self.invoke_accounting_adapter(handler, shadow, head, args)
        } else {
            shadow.0.walker_fallbacks.fetch_add(1, Ordering::Relaxed);
            legacy(self, head, args)
        }
    }

    #[cold]
    pub(in crate::runtime) fn run_accounting_build(
        &mut self,
        legacy: BuiltinFn,
        head: &Expr,
        args: &SharedArgs,
        _proof: BuildProof,
    ) -> Result<Expr, EvalError> {
        let symbol = expr_as_symbol(head);
        if let Some(handler) = symbol.and_then(|s| self.accounting_adapter(s)) {
            let shadow = self.ensure_accounting_shadow();
            self.invoke_accounting_adapter(handler, shadow, head, args)
        } else {
            // Only a companion needs an owned shadow across reentry. Count an
            // ordinary call once, including a refusal from the kernel path.
            {
                let initialized;
                let shadow = match self
                    .accounting_route
                    .as_ref()
                    .and_then(|r| r.shadow.as_ref())
                {
                    Some(shadow) => shadow,
                    None => {
                        initialized = self.ensure_accounting_shadow();
                        &initialized
                    }
                };
                shadow.0.walker_fallbacks.fetch_add(1, Ordering::Relaxed);
            }
            // Replayed or reinstalled catalogs cannot select any kernel
            // specialization. Do no name or route lookup on their behalf.
            if self.has_stock_extract()
                && symbol.is_some_and(|name| {
                    name.name() == "Extract"
                        && name.is_system()
                        && name.identity().is_none()
                        && self.vm_catalog_builtin_is_canonical(*name)
                })
            {
                return self.run_selected_extract(ExtractSelection(()), legacy, head, args);
            }
            legacy(self, head, args)
        }
    }
}
