use super::*;

mod api;
mod engine;
mod literal;
mod reverse;
mod split_trim;
mod state_set;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StringPatternMatchState {
    pub(super) end: usize,
    pub(super) bindings: SymbolExprMap,
}

pub(super) use api::{
    collect_string_cases, split_string_value, string_contains_q, string_count_matches,
    string_delete_matches, string_ends_q, string_free_q, string_match_q, string_position_expr,
    string_starts_q, trim_string_value,
};
pub(super) use engine::{
    best_pattern_match_at_with_bindings, best_pattern_match_end, best_pattern_match_state,
    pattern_match_text,
};
#[cfg(any(test, feature = "suspension-vm"))]
pub(super) use literal::exact_literal_pattern;
pub(super) use literal::linear_literal_match_ranges;
