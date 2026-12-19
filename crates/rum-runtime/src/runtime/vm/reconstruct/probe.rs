//! Test observers for work growth and in-place transitions.

use std::cell::Cell;

thread_local! {
    static UNRESERVED_GROWTHS: Cell<usize> = const { Cell::new(0) };
    static IN_PLACE_LEAVES: Cell<usize> = const { Cell::new(0) };
    static IN_PLACE_BOOLEANS: Cell<usize> = const { Cell::new(0) };
    static RESIDENT_COLLECT_STEPS: Cell<usize> = const { Cell::new(0) };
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

pub(in crate::runtime) fn reset_transitions() {
    IN_PLACE_LEAVES.with(|count| count.set(0));
    IN_PLACE_BOOLEANS.with(|count| count.set(0));
    RESIDENT_COLLECT_STEPS.with(|count| count.set(0));
}

pub(in crate::runtime) fn in_place_leaves() -> usize {
    IN_PLACE_LEAVES.with(Cell::get)
}

pub(in crate::runtime) fn in_place_booleans() -> usize {
    IN_PLACE_BOOLEANS.with(Cell::get)
}

pub(in crate::runtime) fn resident_collect_steps() -> usize {
    RESIDENT_COLLECT_STEPS.with(Cell::get)
}

pub(super) fn note_in_place_leaf() {
    IN_PLACE_LEAVES.with(|count| count.set(count.get() + 1));
}

pub(super) fn note_in_place_boolean() {
    exact::boolean();
    IN_PLACE_BOOLEANS.with(|count| count.set(count.get() + 1));
}

pub(super) fn note_resident_collect() {
    RESIDENT_COLLECT_STEPS.with(|count| count.set(count.get() + 1));
}

pub(in crate::runtime) fn end_exact_observation() {
    exact::boolean();
}

pub(in crate::runtime) mod exact;
