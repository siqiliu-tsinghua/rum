use super::{Epoch, EventKey, EventValue, Retire};
use std::time::Instant;

impl Epoch {
    pub(in crate::runtime) fn event(
        &self,
        key: EventKey,
        delta: EventValue,
        start: Option<Instant>,
    ) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return;
        };
        self.event_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            key,
            delta,
            start,
        );
    }

    pub(in crate::runtime) fn event_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
        key: EventKey,
        delta: EventValue,
        start: Option<Instant>,
    ) {
        let mut data = self.data.lock().unwrap();
        if !self.is_valid() || start.is_some_and(|start| start < data.event_birth) {
            return;
        }
        // Equal clock readings cannot prove membership in this epoch.
        if start.is_some_and(|start| start == data.event_birth) {
            drop(data);
            self.fault_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                Some(_access),
            );
            return;
        }
        if data.events.get(key).is_none() && !data.events.insert(key, EventValue::default()) {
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
            return;
        }
        data.events.get_mut(key).unwrap().add(delta);
    }

    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    pub(in crate::runtime) fn event_rows(&self) -> Vec<(EventKey, EventValue)> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return Vec::new();
        };
        self.event_rows_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
        )
    }

    #[cfg(any(
        test,
        feature = "test-builtin-memory-growth",
        feature = "test-continuation-slots"
    ))]
    pub(in crate::runtime) fn event_rows_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
    ) -> Vec<(EventKey, EventValue)> {
        self.data
            .lock()
            .unwrap()
            .events
            .iter()
            .map(|(key, value)| (key, *value))
            .collect()
    }

    /// Bounded side-index copy for publication; encoding happens after unlock.
    pub(in crate::runtime) fn events(&self) -> Vec<(EventKey, EventValue)> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return Vec::new();
        };
        self.events_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
        )
    }

    pub(in crate::runtime) fn events_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
    ) -> Vec<(EventKey, EventValue)> {
        self.data
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .events
            .iter()
            .map(|(key, value)| (key, *value))
            .collect()
    }
}
