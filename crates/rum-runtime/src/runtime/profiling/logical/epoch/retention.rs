use super::{Data, Epoch, RecordId, Retire};
use std::sync::Arc;

impl Epoch {
    pub(in crate::runtime) fn input_required(&self, id: RecordId) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        self.input_required_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            id,
        )
    }

    pub(in crate::runtime) fn input_required_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        id: RecordId,
    ) {
        let mut data = self.data.lock().unwrap();
        let Some(key) = data.records.get(id).map(|record| record.path.key) else {
            return;
        };
        if let Some(counts) = data.rows.get_mut(key) {
            counts.input_required = counts.input_required.saturating_add(1);
        }
    }

    /// Mark a record that only LP08 retention keeps open. Physical
    /// InputRequired observation is preserved for the total test accessor.
    pub(in super::super) fn observe_silent_retention(&self, record: RecordId) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        self.observe_silent_retention_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            record,
        )
    }

    pub(in super::super) fn observe_silent_retention_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        record: RecordId,
    ) {
        let Some(path) = self.path_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(_access),
            record,
        ) else {
            return;
        };
        path.state.lock().unwrap().pause_transparent = true;
        // Release record-state before taking epoch-data in input_required.
        self.input_required_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            record,
        );
    }

    #[cfg(test)]
    pub(in crate::runtime) fn interval(&self, id: RecordId, nanos: u64, child: u64) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        if let Some(path) = self.path_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(&access),
            id,
        ) {
            path.interval(nanos.saturating_sub(child), false);
        }
    }

    #[cfg(test)]
    pub(in crate::runtime) fn pause(&self, id: RecordId) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        if let Some(path) = self.path_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(&access),
            id,
        ) {
            path.pause();
        }
    }

    pub(in super::super) fn defer_definition(&self, record: RecordId) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        self.defer_definition_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            record,
        )
    }

    pub(in super::super) fn defer_definition_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        record: RecordId,
    ) {
        if !self.is_valid() {
            return;
        }
        let ok = self.data.lock().unwrap().deferred.insert(record, record);
        if !ok {
            self.retire_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
                Retire::DiagnosticCap,
            );
        }
    }
    pub(in super::super) fn take_deferred_definition(
        &self,
        control: &Arc<crate::runtime::RequestInterruptState>,
    ) -> Option<RecordId> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.take_deferred_definition_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            control,
        )
    }

    pub(in super::super) fn take_deferred_definition_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,

        control: &Arc<crate::runtime::RequestInterruptState>,
    ) -> Option<RecordId> {
        let mut data = self.data.lock().unwrap();
        let Data {
            records, deferred, ..
        } = &mut *data;
        deferred
            .remove_matching(|id| {
                records.get(*id).is_some_and(|r| {
                    Arc::ptr_eq(&r.owner.control, control)
                        && r.owner.generation == control.logical_generation()
                })
            })
            .next()
    }
}
