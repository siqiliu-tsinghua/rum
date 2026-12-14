//! Share the adopted runtime phase stack with native calls. A handle
//! names the particular invocation even for recursion at the same PC.
use super::*;

pub(in crate::runtime) struct Invocation {
    phase: Option<(PhaseKey, EpochId, RecordId)>,
    owned: Option<Call>,
}

impl Invocation {
    pub(in crate::runtime) fn open(call: Call, key: AggregateKey) -> Self {
        #[cfg(test)]
        observe::entered(&call, key);
        if let AggregateKey::Runtime { phase, .. } = key {
            if let Some(phase) = PhaseKey::from_name(phase) {
                let record = call.inner.record;
                let epoch = call.inner.epoch.id;
                push_phase(phase, call);
                return Self {
                    phase: Some((phase, epoch, record)),
                    owned: None,
                };
            }
        }
        Self {
            phase: None,
            owned: Some(call),
        }
    }

    pub(in crate::runtime) fn take(&mut self) -> Option<Call> {
        let Some((key, epoch, record)) = self.phase.take() else {
            return self.owned.take();
        };
        let call = take_phase(key)?.call?;
        if call.inner.epoch.id != epoch || call.inner.record != record {
            call.inner.epoch.fault();
            return None;
        }
        Some(call)
    }
}

impl Drop for Invocation {
    fn drop(&mut self) {
        self.take();
    }
}

/// Observe real, allocated records at admission. An input resume reinstalls
/// execution segments and must never pass this entrance a second time.
#[cfg(test)]
pub(in crate::runtime) mod observe {
    use super::*;
    use std::cell::RefCell;

    #[derive(Debug)]
    pub(in crate::runtime) struct Entry {
        pub key: AggregateKey,
        pub depth: usize,
        pub record: RecordId,
        pub parent: Option<RecordId>,
        pub epoch: EpochId,
    }

    thread_local! {
        static ENTRIES: RefCell<Option<Vec<Entry>>> = const { RefCell::new(None) };
    }

    pub(super) fn entered(call: &Call, key: AggregateKey) {
        ENTRIES.with_borrow_mut(|rows| {
            let Some(rows) = rows else { return };
            let path = call.inner.epoch.path(call.inner.record).unwrap();
            assert_eq!(path.key, key);
            rows.push(Entry {
                key,
                depth: path.depth,
                record: path.record,
                epoch: call.inner.epoch.id,
                parent: path.parent.as_deref().map(|p| p.record),
            });
        });
    }

    pub(in crate::runtime) fn capture<T>(run: impl FnOnce() -> T) -> (T, Vec<Entry>) {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                ENTRIES.take();
            }
        }
        let _reset = Reset;
        assert!(ENTRIES.replace(Some(Vec::new())).is_none());
        (run(), ENTRIES.take().unwrap())
    }
}
