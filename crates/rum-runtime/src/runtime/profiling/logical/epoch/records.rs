use super::{
    AggregateKey, Counts, Data, Epoch, Outcome, Owner, Policy, RECORD_PATH_STORAGE_BYTES, Record,
    RecordId, RecordPath, Retire, next_id,
};
use std::sync::{Arc, Mutex, atomic::Ordering};

impl Epoch {
    pub(in crate::runtime) fn open(
        &self,
        owner: Owner,
        parent: Option<RecordId>,
        key: AggregateKey,
        policy: Policy,
    ) -> Option<RecordId> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.open_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            owner,
            parent,
            key,
            policy,
        )
    }

    pub(in crate::runtime) fn open_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,

        owner: Owner,
        parent: Option<RecordId>,
        key: AggregateKey,
        policy: Policy,
    ) -> Option<RecordId> {
        // Refuse before taking the data lock. A refusal must not retire the
        // epoch: the caller is not this lease's thread.

        let mut data = self.data.lock().unwrap();
        if !self.valid.load(Ordering::Relaxed) {
            return None;
        }
        if parent.is_some_and(|id| {
            !data
                .records
                .get(id)
                .is_some_and(|r| r.owner.same(&owner) && r.path.is_open())
        }) {
            drop(data);
            self.fault_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
            );
            return None;
        }
        if data.rows.get(key).is_none() && !data.rows.insert(key, Counts::default()) {
            drop(data);
            self.retire_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
                Retire::DiagnosticCap,
            );
            return None;
        }
        let id = RecordId(next_id());
        let parent_path = parent.and_then(|id| data.records.get(id).map(|r| Arc::clone(&r.path)));
        let Some(storage) = self.budget.claim(RECORD_PATH_STORAGE_BYTES) else {
            drop(data);
            self.retire_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
                Retire::DiagnosticCap,
            );
            return None;
        };
        let path = Arc::new(RecordPath {
            record: id,
            depth: parent_path.as_ref().map_or(1, |p| p.depth + 1),
            parent: crate::runtime::accumulator_chain::AccumulatorChain::new(parent_path),
            owner: owner.clone(),
            key,
            state: Mutex::new(super::module::initial_state(key)),
            _storage: storage,
        });
        let parent_path = path.parent.clone();
        if !data.records.insert(
            id,
            Record {
                owner,
                parent,
                policy,
                path,
            },
        ) {
            drop(data);
            self.retire_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
                Retire::DiagnosticCap,
            );
            return None;
        }
        if let Some(parent) = parent_path.as_deref() {
            parent.state.lock().unwrap().children += 1;
        }
        if let Some(counts) = data.rows.get_mut(key) {
            counts.open += 1;
        }
        Some(id)
    }

    pub(in crate::runtime) fn close(&self, id: RecordId, outcome: Result<Outcome, Retire>) -> bool {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.close_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
            id,
            outcome,
        )
    }

    pub(in crate::runtime) fn close_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
        id: RecordId,
        outcome: Result<Outcome, Retire>,
    ) -> bool {
        let mut data = self.data.lock().unwrap();
        let Some(path) = data.records.get(id).map(|r| Arc::clone(&r.path)) else {
            return false;
        };
        data.deferred.remove(id);
        let Data { records, rows, .. } = &mut *data;
        if !super::totals::terminal(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            &path,
            rows,
            outcome,
        ) {
            return false;
        }
        super::totals::settle(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            path,
            rows,
            |id| {
                records.remove(id);
            },
        );
        true
    }

    pub(in crate::runtime) fn inspect(
        &self,
        id: RecordId,
    ) -> Option<(Owner, Option<RecordId>, Policy)> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.inspect_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            id,
        )
    }

    pub(in crate::runtime) fn inspect_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,

        id: RecordId,
    ) -> Option<(Owner, Option<RecordId>, Policy)> {
        self.data
            .lock()
            .unwrap()
            .records
            .get(id)
            .filter(|r| r.path.is_open())
            .map(|r| (r.owner.clone(), r.parent, r.policy))
    }

    pub(in crate::runtime) fn path(&self, id: RecordId) -> Option<Arc<RecordPath>> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.path_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(&access),
            id,
        )
    }

    pub(in crate::runtime) fn path_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
        id: RecordId,
    ) -> Option<Arc<RecordPath>> {
        self.data
            .lock()
            .unwrap()
            .records
            .get(id)
            .map(|r| Arc::clone(&r.path))
    }
}
