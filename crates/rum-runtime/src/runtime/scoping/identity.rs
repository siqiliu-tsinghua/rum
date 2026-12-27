//! Process identities. The high three bits are disjoint class tags. The
//! counters belong to the process, so a session rollback cannot recycle IDs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub(in crate::runtime) const MAX_SERIAL: u64 = (1 << 61) - 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(in crate::runtime) enum FreshClass {
    Local,
    Sealed,
    Alpha,
}

impl FreshClass {
    pub(in crate::runtime) const fn tag(self) -> u64 {
        match self {
            Self::Local => 1 << 61,
            Self::Sealed => 1 << 62,
            Self::Alpha => 1 << 63,
        }
    }

    // Reject mixed tags and a tag with no payload. Named generations are
    // handled separately by the caller.
    #[inline]
    pub(in crate::runtime) fn from_fresh_id(id: u64) -> Option<Self> {
        if id & MAX_SERIAL == 0 {
            return None;
        }
        [Self::Local, Self::Sealed, Self::Alpha]
            .into_iter()
            .find(|class| id & !MAX_SERIAL == class.tag())
    }

    const fn counter(self) -> &'static AtomicU64 {
        static LOCAL: AtomicU64 = AtomicU64::new(0);
        static SEALED: AtomicU64 = AtomicU64::new(0);
        static ALPHA: AtomicU64 = AtomicU64::new(0);
        match self {
            Self::Local => &LOCAL,
            Self::Sealed => &SEALED,
            Self::Alpha => &ALPHA,
        }
    }

    // Snapshot rank checks and interval reservations must refer to the
    // same atomics as ordinary mints, even across the crate boundary.
    // Keep the three storage locations private to the minting code.
    #[cold]
    #[inline(never)]
    fn counters() -> &'static [&'static AtomicU64; 3] {
        static ALL: [&AtomicU64; 3] = [
            FreshClass::Local.counter(),
            FreshClass::Sealed.counter(),
            FreshClass::Alpha.counter(),
        ];
        &ALL
    }

    #[inline]
    pub(in crate::runtime) fn last_serial(self) -> u64 {
        Self::counters()[self as usize].load(Ordering::Relaxed)
    }

    pub(in crate::runtime) fn mint(self) -> Option<u64> {
        let id = self.reserve(1)?.identity(0)?;
        #[cfg(test)]
        if self == Self::Sealed {
            LAST_SEALED_MINT.set(Some(id));
        }
        Some(id)
    }

    #[inline]
    pub(in crate::runtime) fn reserve_before(
        self,
        count: u64,
        until: Instant,
    ) -> Option<Reservation> {
        reserve_while(Self::counters()[self as usize], self, count, || {
            Instant::now() < until
        })
    }

    pub(in crate::runtime) fn reserve(self, count: u64) -> Option<Reservation> {
        reserve(self.counter(), self, count)
    }
}

/// Each zero-based rank denotes exactly one member of a reserved interval.
pub(in crate::runtime) struct Reservation {
    base: u64,
    count: u64,
}

impl Reservation {
    pub(in crate::runtime) fn identity(&self, rank: u64) -> Option<u64> {
        (rank < self.count).then(|| self.base + (rank + 1))
    }
}

fn reserve(counter: &AtomicU64, class: FreshClass, count: u64) -> Option<Reservation> {
    reserve_while(counter, class, count, || true)
}

fn reserve_while(
    counter: &AtomicU64,
    class: FreshClass,
    count: u64,
    mut allowed: impl FnMut() -> bool,
) -> Option<Reservation> {
    // These counters publish no other data. Atomic modification order alone
    // makes single mints and whole imported intervals mutually exclusive.
    let previous = counter
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            if !allowed() {
                return None;
            }
            last.checked_add(count).filter(|end| *end <= MAX_SERIAL)
        })
        .ok()?;
    Some(Reservation {
        base: class.tag() | previous,
        count,
    })
}

// A global counter delta would race with unrelated tests on other threads.
#[cfg(test)]
thread_local! {
    pub(in crate::runtime) static LAST_SEALED_MINT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests;
