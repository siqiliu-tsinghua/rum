//! Transfer cumulative output across a VM wake or retirement.

use super::retained::ActiveValues;
use super::*;

/// Box the cache with the report to keep existing expression slots small.
pub(in crate::runtime) struct ActiveReport {
    output: ReportedOutput,
    cached: std::cell::OnceCell<Option<usize>>,
}

impl ActiveReport {
    /// Immutable until the driver takes it back. Price only at the first
    /// armed checkpoint, even if a nested guest arms the limit.
    pub(super) fn bytes(&self) -> Option<usize> {
        *self.cached.get_or_init(|| self.output.backing_bytes())
    }
}

impl AccountingRoute {
    pub(in crate::runtime) fn active_reports(&self) -> impl Iterator<Item = &ReportedOutput> {
        self.prefixes
            .iter()
            .filter_map(|prefix| match &prefix.values {
                ActiveValues::Report(report) => Some(&report.output),
                _ => None,
            })
    }
}

impl Session {
    /// A pending report leaves S before wake or cancellation cleanup. Lend
    /// the immutable buffers to R until guest work ends, including on unwind.
    /// Ordered delivery already leases the buffers, but its trace still needs
    /// a root. Only control storage (box and prefix capacity) contributes to S.
    pub(in crate::runtime) fn with_active_report<T>(
        &mut self,
        output: ReportedOutput,
        lease: Option<RetentionLease>,
        run: impl FnOnce(&mut Self) -> T,
    ) -> Option<(ReportedOutput, T)> {
        use crate::runtime::debug_tools::resources::MemoryOwner;
        use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

        if output.trace.capacity() == 0
            && (lease.is_some()
                || (output.prints.capacity() == 0 && output.messages.capacity() == 0))
        {
            return Some((output, run(self)));
        }
        let route = self.accounting_route.get_or_insert_with(Default::default);
        route.prefixes.push(ActivePrefix {
            values: ActiveValues::Report(Box::new(ActiveReport {
                output,
                cached: Default::default(),
            })),
            charged: lease.is_some(),
        });
        self.refresh_memory_owner(MemoryOwner::AccountingRoute);
        let outcome = catch_unwind(AssertUnwindSafe(|| run(self)));
        let frame = self
            .accounting_route
            .as_mut()
            .and_then(|route| route.prefixes.pop());
        self.refresh_memory_owner(MemoryOwner::AccountingRoute);
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => resume_unwind(payload),
        };
        let ActiveValues::Report(report) = frame?.values else {
            return None;
        };
        Some((report.output, result))
    }
}
