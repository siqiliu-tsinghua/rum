//! Expected control, builtin and Catch identities and their legacy key projection.
use rum_runtime::LogicalProfileSnapshot;
use std::collections::BTreeSet;

pub(super) const CONTROL_PHASES: [&str; 7] = [
    "while.test.evaluate",
    "while.test.suspend",
    "while.body.evaluate",
    "while.body.suspend",
    "compound.item.evaluate",
    "compound.item.suspend",
    "function.apply.evaluate",
];

pub(super) const CONTROL_CELLS: [&str; 13] = [
    "lp06.while.test.once",
    "lp06.while.test.twice",
    "lp06.while.body.break",
    "lp06.while.body.continue",
    "lp06.compound.items",
    "lp06.compound.next_throw",
    "lp06.function.return.twice",
    "lp06.function.ok",
    "lp06.status.projection_value",
    "lp06.status.projection_return",
    "lp06.status.value_return",
    "lp06.status.raw_failure",
    "lp06.status.raw_success",
];

/// Match the native key's source against the original legacy invocation key.
pub(super) fn control_legacy_keys(
    snapshot: &LogicalProfileSnapshot,
    selected: &[&str],
) -> BTreeSet<String> {
    snapshot
        .logical
        .keys()
        .filter_map(|key| {
            let parts = key.split('|').collect::<Vec<_>>();
            if parts[0] != "runtime" || !selected.contains(&parts[1]) {
                return None;
            }
            let phase = parts[1];
            let source = (parts[2] != "-").then(|| match parts[2].rsplit_once('`') {
                Some((context, name)) => rum_core::Symbol::new(format!("{context}`"), name),
                None => rum_core::Symbol::from_name(parts[2]),
            });
            Some(format!(
                "Runtime {{ phase: {phase:?}, source: {source:?} }}"
            ))
        })
        .collect()
}

pub(super) const CATCH_PHASES: [&str; 3] = [
    "catch.eval.total",
    "catch.body.evaluate",
    "catch.resume_after_body",
];

pub(super) const BUILTIN_CATCH_CELLS: [&str; 19] = [
    "lp06.builtin.ok",
    "lp06.builtin.cleanup.twice",
    "lp06.builtin.cleanup.throw",
    "lp06.builtin.return",
    "lp06.builtin.no_handler",
    "lp06.catch.body",
    "lp06.catch.handler.twice",
    "lp06.catch.handler_error",
    "lp06.catch.form",
    "lp06.catch.match",
    "lp06.catch.match_miss",
    "lp06.catch.bypass_form",
    "lp06.catch.bypass_match",
    "lp06.catch.ok",
    "lp06.catch.invalid_arity",
    "lp06.catch.return",
    "lp06.catch.bypass_no_form",
    "lp06.catch.bypass_miss",
    "lp06.catch.match_error",
];
