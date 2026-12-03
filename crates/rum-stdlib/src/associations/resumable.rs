use super::*;

mod aggregate;
mod key_select;
mod key_sort;
mod map;

pub(crate) use self::{
    aggregate::{eval_counts_by, eval_merge, eval_merge_nested},
    key_select::eval_key_select,
    key_sort::{eval_key_sort_by, sort_key_entries_with_ordering},
    map::eval_association_map,
};

pub(super) fn one_or_two_argument_count_message(symbol: &str, count: usize) -> String {
    format!("{symbol} called with {count} arguments; 1 or 2 arguments are expected.")
}

pub(super) fn one_to_three_argument_count_message(symbol: &str, count: usize) -> String {
    format!("{symbol} called with {count} arguments; 1, 2, or 3 arguments are expected.")
}

#[cfg(any(test, feature = "suspension-vm"))]
pub(crate) use key_sort::key_sort_ordering_precedes as vm_key_precedes;

#[cfg(any(test, feature = "suspension-vm"))]
pub(super) use map::vm_report_invalid_association_map_value;
