use super::*;
use std::sync::OnceLock;

static CURRENT: OnceLock<Mutex<Current>> = OnceLock::new();

#[derive(Default)]
struct Current {
    epoch: Option<Arc<Epoch>>,
    failed: Option<EpochId>,
}

fn current_slot() -> &'static Mutex<Current> {
    CURRENT.get_or_init(|| Mutex::new(Current::default()))
}

#[cfg(test)]
pub(in crate::runtime) fn test_limit(
    lease: &crate::runtime::profiling::lease::TestLease,
    limit: usize,
) {
    reset_for_lease(lease);
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit() else {
        return;
    };
    current_slot().lock().unwrap().epoch = Epoch::new_unleased(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
        limit,
    );
}

/// The leased epoch when one already exists. Unlike `current`, this does not
/// construct an epoch: a direct definition flush has no active segment, and
/// creating one here would attach the deferred record to the wrong owner.
pub(in crate::runtime) fn existing() -> Option<Arc<Epoch>> {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit() else {
        return None;
    };
    existing_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
    )
}

pub(in crate::runtime) fn existing_admitted(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::Admitted,
) -> Option<Arc<Epoch>> {
    current_slot().lock().unwrap().epoch.clone()
}

/// Capture the current identity, including sticky initial failure, without
/// creating an epoch or borrowing a replacement during publication.
pub(in crate::runtime) fn publication_state() -> (Option<Arc<Epoch>>, Option<u64>) {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit() else {
        return (None, None);
    };
    publication_state_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
    )
}

pub(in crate::runtime) fn publication_state_admitted(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::Admitted,
) -> (Option<Arc<Epoch>>, Option<u64>) {
    let slot = current_slot()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());

    (slot.epoch.clone(), slot.failed.map(|id| id.0))
}

pub(in crate::runtime) fn current() -> Option<Arc<Epoch>> {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit() else {
        return None;
    };
    current_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
    )
}

pub(in crate::runtime) fn current_admitted(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::Admitted,
) -> Option<Arc<Epoch>> {
    let mut slot = current_slot().lock().unwrap();

    if slot.epoch.is_none() && slot.failed.is_none() {
        slot.epoch = Epoch::new_unleased(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            16 * 1024 * 1024,
        );
        if slot.epoch.is_none() {
            let id = EpochId(next_id());
            slot.failed = Some(id);
            eprintln!(
                "rum-profile logical epoch={} valid=false reason=diagnostic-cap",
                id.0
            );
        }
    }
    slot.epoch.clone()
}

pub(super) fn reset_unleased(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::ExclusiveAdmitted,
) {
    let mut slot = current_slot().lock().unwrap();
    slot.failed = None;
    super::collector::clear_registrations_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access.admitted(),
    );
    if let Some(old) = slot.epoch.take() {
        old.retire_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(_access.admitted()),
            Retire::ProfileReset,
        );
    }
    // Records are already retired. Dropping a leftover boundary closes
    // nothing and cannot fault a missing record.
    super::collector::clear_stash_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access.admitted(),
    );
}

#[cfg(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
))]
pub(in crate::runtime) fn reset_for_lease(lease: &crate::runtime::profiling::lease::TestLease) {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit_exclusive() else {
        return;
    };
    let _ = lease;
    reset_unleased(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
    );
}

pub(in crate::runtime) fn drop_session(session: &crate::runtime::Session) {
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    let Some(access) = crate::runtime::profiling::lease::admit() else {
        return;
    };
    drop_session_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        &access,
        session,
    )
}

pub(in crate::runtime) fn drop_session_admitted(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::Admitted,
    session: &crate::runtime::Session,
) {
    let control = Arc::clone(&session.request_interrupt_control.borrow());
    super::collector::drop_belonging_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access,
        &control,
    );
    if let Some(epoch) = current_slot().lock().unwrap().epoch.as_ref() {
        epoch.abandon_owner_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            Some(_access),
            &control,
            Retire::SessionDrop,
        );
    }
}

pub(in crate::runtime) fn summary(
    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    _access: &crate::runtime::profiling::lease::Admitted,
) {
    let slot = current_slot().lock().unwrap();
    if let Some(epoch) = slot.epoch.as_ref() {
        eprintln!(
            "rum-profile logical epoch={} valid={} faults={} context_leases={}",
            epoch.id.0,
            epoch.valid.load(Ordering::Relaxed),
            epoch.faults.load(Ordering::Relaxed),
            epoch.contexts.load(Ordering::Relaxed)
        );
    } else if let Some(id) = slot.failed {
        eprintln!(
            "rum-profile logical epoch={} valid=false reason=diagnostic-cap",
            id.0
        );
    }
}

/// Retire the prior current epoch at handoff before waiting for retained owners.
/// A prior owner may need to reacquire the lease to release its retained charge.
#[cfg(test)]
pub(in crate::runtime) fn lease_drained() -> crate::runtime::profiling::lease::TestLease {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let lease = crate::runtime::profiling::lease::lease();
        reset_for_lease(&lease);
        if budget::process_bytes() == 0 {
            return lease;
        }
        drop(lease);
        drain_for_lease(deadline);
        std::thread::yield_now();
    }
}

#[cfg(test)]
fn drain_for_lease(deadline: std::time::Instant) {
    while budget::process_bytes() != 0 {
        super::lease_release::release_deferred_charge();
        assert!(
            std::time::Instant::now() < deadline,
            "diagnostic drain stalled at {} bytes",
            budget::process_bytes()
        );
        std::thread::yield_now();
    }
}
