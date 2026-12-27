use super::{Data, Epoch, Retire};
use std::sync::{Arc, atomic::Ordering};

impl Epoch {
    pub(in crate::runtime) fn retire(&self, reason: Retire) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.retire_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
            reason,
        )
    }

    pub(in crate::runtime) fn retire_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
        reason: Retire,
    ) {
        if !self.valid.swap(false, Ordering::Relaxed) {
            return;
        }
        let mut data = self.data.lock().unwrap();
        for _ in data.deferred.remove_matching(|_| true) {}
        let Data { records, rows, .. } = &mut *data;
        for record in records.remove_matching(|_| true) {
            super::totals::terminal(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                &record.path,
                rows,
                Err(reason),
            );
            super::totals::settle(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                record.path,
                rows,
                |_| {},
            );
        }
        self.contexts.store(0, Ordering::Relaxed);
        // Reasons are a closed enum; printing does not retain an unbounded log.
        eprintln!(
            "rum-profile logical epoch={} valid=false reason={reason:?}",
            self.id.0
        );
    }

    pub(in crate::runtime) fn fault(&self) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.fault_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
        )
    }

    pub(in crate::runtime) fn fault_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
    ) {
        self.faults.fetch_add(1, Ordering::Relaxed);
        self.retire_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            Retire::InstrumentationFault,
        );
    }

    pub(in crate::runtime) fn abandon_owner(
        &self,
        control: &Arc<crate::runtime::RequestInterruptState>,
        reason: Retire,
    ) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.abandon_owner_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
            control,
            reason,
        )
    }

    pub(in crate::runtime) fn abandon_owner_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,

        control: &Arc<crate::runtime::RequestInterruptState>,
        reason: Retire,
    ) {
        let mut data = self.data.lock().unwrap();
        {
            let Data {
                records, deferred, ..
            } = &mut *data;
            for _ in deferred.remove_matching(|id| {
                records
                    .get(*id)
                    .is_some_and(|r| Arc::ptr_eq(&r.owner.control, control))
            }) {}
        }
        let Data { records, rows, .. } = &mut *data;
        for record in records.remove_matching(|r| Arc::ptr_eq(&r.owner.control, control)) {
            super::totals::terminal(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                &record.path,
                rows,
                Err(reason),
            );
            super::totals::settle(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                record.path,
                rows,
                |_| {},
            );
        }
    }
}
