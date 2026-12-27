use super::index::Index;
use super::synchronous::{EventKey, EventValue};
use super::*;
use budget::{Budget, Storage};
use record::Record;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};
use std::time::Instant;

mod current;
mod events;
mod records;
mod retention;
mod retirement;
mod snapshot;

pub(in crate::runtime) use current::*;

pub(in crate::runtime) const RECORD_PATH_STORAGE_BYTES: usize =
    std::mem::size_of::<RecordPath>() + 2 * std::mem::size_of::<usize>();

#[cfg(test)]
#[path = "../tests/synchronous_families.rs"]
mod synchronous_families;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(in crate::runtime) fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub(in crate::runtime) struct Epoch {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    lease_generation: u64,
    pub(in crate::runtime) id: EpochId,
    pub(in crate::runtime) valid: AtomicBool,
    pub(in crate::runtime) contexts: AtomicUsize,
    pub(in crate::runtime) faults: AtomicU64,
    pub(in crate::runtime) queue_arena: Mutex<
        Option<(
            std::sync::Weak<crate::runtime::suspension::QueueArena>,
            Storage,
        )>,
    >,
    budget: Arc<Budget>,
    data: Mutex<Data>,
    _storage: Storage,
}
struct Data {
    records: Index<RecordId, Record>,
    rows: Index<AggregateKey, Counts>,
    deferred: Index<RecordId, RecordId>,
    events: Index<EventKey, EventValue>,
    event_birth: Instant,
}

impl Epoch {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    pub(in crate::runtime) fn lease_generation(&self) -> u64 {
        self.lease_generation
    }

    pub(in crate::runtime) fn is_valid(&self) -> bool {
        self.valid.load(Ordering::Relaxed)
    }
    fn new_unleased(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        limit: usize,
    ) -> Option<Arc<Self>> {
        let budget = Budget::new(limit)?;
        let storage =
            budget.claim(std::mem::size_of::<Self>() + 2 * std::mem::size_of::<usize>())?;
        let records_storage = budget.claim(0)?;
        let rows_storage = budget.claim(0)?;
        let deferred_storage = budget.claim(0)?;
        let event_storage = budget.claim(0)?;
        Some(Arc::new(Self {
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            lease_generation: _access.generation(),
            id: EpochId(next_id()),
            valid: AtomicBool::new(true),
            contexts: AtomicUsize::new(0),
            faults: AtomicU64::new(0),
            budget,
            queue_arena: Mutex::new(None),
            data: Mutex::new(Data {
                records: Index::new(records_storage),
                rows: Index::new(rows_storage),
                deferred: Index::new(deferred_storage),
                events: Index::new(event_storage),
                event_birth: Instant::now(),
            }),
            _storage: storage,
        }))
    }

    /// Tests construct an epoch only while they hold the process lease.
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    pub(in crate::runtime) fn for_test(
        lease: &crate::runtime::profiling::lease::TestLease,
        limit: usize,
    ) -> Option<Arc<Self>> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        let _ = lease;
        Self::new_unleased(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            limit,
        )
    }

    pub(in crate::runtime) fn storage(&self, bytes: usize) -> Option<Storage> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.storage_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            bytes,
        )
    }

    pub(in crate::runtime) fn storage_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        bytes: usize,
    ) -> Option<Storage> {
        // An unregistered thread must not charge this epoch while a test
        // lease is current. The header lives in that thread's TLS until the
        // thread exits, which outlives the test. Production builds omit this.
        if !self.valid.load(Ordering::Relaxed) {
            return None;
        }
        let claim = self.budget.claim(bytes);
        if claim.is_none() {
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
        claim
    }
}

/// Production counter reset. Callers outside `profiling::reset` cannot mint
/// `ProductionReset`, so a test cannot reach this without the lease.
pub(in crate::runtime::profiling) fn reset_production(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::ExclusiveAdmitted,

    _token: super::super::reset::ProductionReset,
) {
    reset_unleased(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access,
    );
}

#[cfg(test)]
#[path = "../tests/brief713_context_drop.rs"]
mod brief713_context_drop;

#[cfg(test)]
impl Epoch {
    pub(in crate::runtime) fn test_budget_bytes(&self) -> usize {
        self.budget.test_bytes()
    }

    pub(in crate::runtime) fn test_budget_probe(&self) -> BudgetProbe {
        self.budget.test_probe()
    }
}
