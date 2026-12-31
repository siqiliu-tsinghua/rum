//! Private option owners. Defaults and merged occurrences share one buffer;
//! the prefix boundary is immutable. Only borrowed read access crosses the
//! consumer API. All mutation and publication remain inside this module.
use super::lease::Mode;
use super::retained::{ActivePrefix, ActiveValues, expr_bytes, values_bytes};
use super::*;
use std::marker::PhantomData;
#[cfg(test)]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

pub(super) mod buffer;
mod driver;
use buffer::Buffer;
pub(in crate::runtime) use driver::{drive, resume};

#[cfg(test)]
#[path = "tests/options.rs"]
mod tests;

/// A read-only option view whose lifetime is bounded by the kernel's retained
/// owner and activation bridge. Cloning an expression creates a new occurrence
/// with its own retention obligation; this view grants no receipt for copies.
///
/// ```no_run
/// use rum_core::Expr;
/// use rum_runtime::kernel_api::RetainedOptions;
/// fn inspect(view: RetainedOptions<'_>) { let borrowed: &[Expr] = &view; }
/// ```
///
/// ```compile_fail,E0616
/// use rum_runtime::kernel_api::RetainedOptions;
/// fn extract(view: RetainedOptions<'_>) { let raw = view.values; }
/// ```
///
/// ```compile_fail
/// use rum_core::Expr;
/// use rum_runtime::kernel_api::RetainedOptions;
/// fn escape(view: RetainedOptions<'_>) -> &'static [Expr] { &view }
/// ```
pub struct RetainedOptions<'a> {
    values: &'a [Expr],
}

impl std::ops::Deref for RetainedOptions<'_> {
    type Target = [Expr];
    fn deref(&self) -> &[Expr] {
        self.values
    }
}

impl<'a> IntoIterator for RetainedOptions<'a> {
    type Item = &'a Expr;
    type IntoIter = std::slice::Iter<'a, Expr>;
    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}

pub(in crate::runtime) struct OptionState<M: Mode> {
    values: M::Options,
    receipt: M::Receipt,
    defaults: usize,
    generation: u64,
    domain: M::OptionDomain,
}

const SHARED_BYTES: usize = size_of::<Vec<Expr>>() + 2 * size_of::<usize>();

/// A scoped mutable borrow makes cleanup unconditional, including unwinding,
/// without catching and rethrowing each callback's panic.
struct OptionBridge<'a, M: Mode> {
    session: &'a mut Session,
    mode: PhantomData<M>,
}

impl<M: Mode> Drop for OptionBridge<'_, M> {
    #[inline(always)]
    fn drop(&mut self) {
        self.session
            .accounting_route
            .as_mut()
            .expect("option bridge route")
            .prefixes
            .pop()
            .expect("live option bridge");
        // Popping changes neither allocated capacity nor any S root. A late
        // arm has already observed the route's capacity during initialization.
        if M::ARMED {
            self.session.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::AccountingRoute,
            );
        }
    }
}

impl<M: Mode> OptionBridge<'_, M> {
    #[inline(always)]
    fn run<T>(
        session: &mut Session,
        values: ActiveValues,
        body: impl FnOnce(&mut Session) -> T,
    ) -> T {
        session
            .accounting_route
            .get_or_insert_with(Default::default)
            .prefixes
            .push(ActivePrefix {
                values,
                charged: M::ARMED,
            });
        let bridge = OptionBridge::<M> {
            session,
            mode: PhantomData,
        };
        if M::ARMED {
            bridge.session.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::AccountingRoute,
            );
        }
        body(bridge.session)
    }
}

impl Session {
    /// Only a noncontiguous SameTest suffix needs an owned buffer for the
    /// slice-based reader. Reuse the option bridge so late arming sees it
    /// without walking rule trees on ordinary unarmed calls.
    #[doc(hidden)]
    pub fn merged_same_test_groups<'a, R: crate::runtime::options::OptionReentry>(
        &mut self,
        reentry: R,
        head: &Expr,
        args: &[Expr],
        explicit: impl Iterator<Item = &'a Expr> + Clone,
    ) -> Result<Expr, EvalError> {
        self.admit_same_test_storage(Some(SHARED_BYTES), explicit.clone())?;
        let mut rules = Vec::with_capacity(explicit.clone().count());
        rules.extend(explicit.cloned());
        let rules = Arc::new(rules);
        let values = ActiveValues::Shared(rules.clone());
        let merge =
            |s: &mut Session| s.merged_option_exprs_for_system_symbol(reentry, head, args, &rules);
        if self.current_memory_limit.is_some() {
            let mut receipt = AccountingShadow::receipt(self);
            receipt.resize(values.bytes());
            OptionBridge::<AccountingShadow>::run(self, values, |s| {
                // Include actual capacity and any activation stack growth.
                s.admit_same_test_storage(Some(0), [])?;
                merge(s)
            })
        } else {
            OptionBridge::<Unarmed>::run(self, values, merge)
        }
    }
}

#[inline(always)]
pub(in crate::runtime) fn snapshot<M: Mode>(
    session: &mut Session,
    symbol: &Symbol,
    explicit: &[Expr],
) -> Result<OptionState<M>, EvalError> {
    // The SymbolOptions intermediate is destroyed before this boundary admits
    // any guest work. It is never kept alive over a callback.
    let values = M::Options::snapshot(session, symbol, explicit);
    let defaults = values.len();
    let state = OptionState {
        values,
        receipt: M::receipt(session),
        defaults,
        generation: session.option_domain_generation(),
        domain: M::option_domain(session),
    };
    state.charge(session)
}

impl<M: Mode> OptionState<M> {
    fn charge(mut self, session: &mut Session) -> Result<Self, EvalError> {
        if M::ARMED {
            M::resize(&mut self.receipt, || self.values.bytes());
            session.enforce_active_memory_limit_for_projected_bytes(0)?;
        }
        Ok(self)
    }

    fn adopt(&mut self, session: &mut Session, value: Expr) -> Result<(), EvalError> {
        let mut incoming = M::receipt(session);
        M::resize(&mut incoming, || Some(expr_bytes(&value)));
        self.adopt_charged(session, value, incoming)
    }

    // A waking driver already owns a receipt for this exact value while
    // importing the working prefix. Keep it through reserve, then transfer
    // the occurrence to the destination without another admission in between.
    fn adopt_charged(
        &mut self,
        session: &mut Session,
        value: Expr,
        incoming: M::Receipt,
    ) -> Result<(), EvalError> {
        if !M::ARMED {
            self.values.push(value);
            return Ok(());
        }
        let mut bytes = M::bytes(&self.receipt);
        let values = &mut self.values;
        if values.len() == values.capacity() {
            let capacity = values.capacity();
            if M::ARMED {
                let desired = capacity.max(2).checked_mul(2);
                let projected = desired
                    .and_then(|n| n.checked_sub(capacity))
                    .and_then(|n| n.checked_mul(size_of::<Expr>()));
                session.enforce_active_memory_limit_for_projected_bytes(projected.ok_or(
                    EvalError::MemoryConstraintExceeded {
                        limit: session.current_memory_limit.unwrap_or(usize::MAX),
                    },
                )?)?;
            }
            values.reserve();
            if M::ARMED {
                bytes = bytes.and_then(|n| {
                    n.checked_add((values.capacity() - capacity).checked_mul(size_of::<Expr>())?)
                });
                M::resize(&mut self.receipt, || bytes);
            }
        }
        if M::ARMED {
            bytes = bytes
                .and_then(|n| n.checked_sub(size_of::<Expr>()))
                .and_then(|n| n.checked_add(expr_bytes(&value)));
        }
        values.push(value);
        drop(incoming);
        M::resize(&mut self.receipt, || bytes);
        if M::ARMED {
            session.enforce_active_memory_limit_for_projected_bytes(0)?;
        }
        Ok(())
    }

    /// The shared owner stays on the session's explicit activation stack while
    /// borrowed views are used. Cleanup runs on ordinary errors and unwinding.
    #[inline(always)]
    fn guest<T>(&self, session: &mut Session, body: impl FnOnce(&mut Session) -> T) -> T {
        OptionBridge::<M>::run(session, self.values.active(), body)
    }

    fn arm(self, session: &mut Session) -> Result<OptionState<AccountingShadow>, EvalError> {
        assert!(!M::ARMED, "only the unarmed owner changes specialization");
        OptionState {
            values: self.values.arm(),
            receipt: AccountingShadow::receipt(session),
            defaults: self.defaults,
            generation: self.generation,
            domain: AccountingShadow::option_domain(session),
        }
        .charge(session)
    }

    fn freeze<C: RetentionContinuation>(
        self,
        session: &mut Session,
        error: EvalError,
        continuation: impl FnOnce() -> C,
    ) -> EvalError {
        if !matches!(error, EvalError::InputRequired { .. }) || session.pending_suspension.is_none()
        {
            return error;
        }
        let values = match self.values.into_vec(session) {
            Ok(values) => values,
            Err(error) => {
                session.abandon_pending_suspension(
                    crate::runtime::suspension::AbandonReason::HelperBestEffortDiscard,
                );
                return error;
            }
        };
        let cx = RetentionContext::<M> {
            session,
            brand: PhantomData,
            mode: PhantomData,
        };
        cx.suspend(
            RetainedValues {
                values,
                receipt: self.receipt,
                brand: PhantomData,
            },
            error,
            continuation,
        )
        .outcome
        .expect_err("freezing preserves the exception")
    }
}

mod terminal;
