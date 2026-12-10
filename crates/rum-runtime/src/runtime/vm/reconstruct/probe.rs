//! Test observer for work growth inside a rewrite expansion.

use std::cell::Cell;

thread_local! {
    static UNRESERVED_GROWTHS: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::runtime) fn reset() {
    UNRESERVED_GROWTHS.with(|count| count.set(0));
}

pub(in crate::runtime) fn unreserved_growths() -> usize {
    UNRESERVED_GROWTHS.with(Cell::get)
}

pub(super) fn note() {
    UNRESERVED_GROWTHS.with(|count| count.set(count.get() + 1));
}
