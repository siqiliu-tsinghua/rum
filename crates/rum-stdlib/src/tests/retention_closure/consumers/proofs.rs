//! Keep the selector, the two P derivations, and their executable observers
//! reviewable separately from earned body marks. The flat file pins include
//! methods, macros, local helpers and exits outside the seven anchor spans.
use super::super::{
    local,
    model::{Source, block, signature, tokens},
    resolve,
};
use super::EXPECTED;
use std::collections::BTreeSet;

const SELECTOR: &str = "rum_stdlib::option_consumers::same_test::effective_same_test";

fn selector(source: &Source) -> Result<(), String> {
    let f = resolve::function(source, SELECTOR)?;
    if tokens(&f.sig())
        != signature(
            "fn effective_same_test(option_exprs: RetainedOptions<'_>,) -> Option<BorrowedSameTest<'_>>",
        )
        || tokens(&f.body())
            != block(
                r#"{
            let mut same_test = None;
            for expr in option_exprs {
                same_test = Some(same_test_rule(expr)?);
            }
            let test = same_test?;
            (!is_system_symbol_name(test.value, "Automatic")).then_some(test)
        }"#,
            )
    {
        return Err("SameTest selector must return the last borrowed RHS".into());
    }
    for id in source.functions.keys() {
        if id.ends_with("::effective_same_test") && id != SELECTOR {
            return Err(format!("unexpected SameTest selector: {id}"));
        }
    }
    for id in EXPECTED
        .iter()
        .filter(|e| e.status == "Borrowed")
        .flat_map(|e| e.functions)
    {
        let body = tokens(&resolve::function(source, id)?.body());
        if !body.contains("let same_test = effective_same_test (option_exprs) ;")
            || body.contains("value . clone ()")
            || body.contains("value () . clone ()")
        {
            return Err(format!("SameTest must stay borrowed: {id}"));
        }
    }
    Ok(())
}

fn callers<'a>(
    source: &Source,
    name: &str,
    expected: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    let found = source
        .functions
        .values()
        .flatten()
        .filter(|f| f.body.contains(name))
        .map(|f| f.id.as_str())
        .collect::<BTreeSet<_>>();
    if found != expected.into_iter().collect() {
        return Err(format!("consumer uses changed for {name}: {found:?}"));
    }
    Ok(())
}

pub(super) fn verify(source: &Source) -> Result<(), String> {
    selector(source)?;
    callers(
        source,
        "effective_same_test",
        EXPECTED
            .iter()
            .filter(|e| e.status == "Borrowed")
            .flat_map(|e| e.functions.iter().copied()),
    )?;
    callers(
        source,
        "parse_align_columns_options",
        ["rum_stdlib::strings::scripting::text_shape::eval_align_columns_with_options"],
    )?;
    callers(
        source,
        "parse_url_parse_options",
        ["rum_stdlib::strings::scripting::url::eval_url_parse_with_options"],
    )?;

    // A change requires re-reviewing the occurrence bound and rerunning the
    // corresponding red and green controls before updating the affected pin.
    let mut stale = Vec::new();
    for (base, files) in [
        ("crates/rum-stdlib/src", STDLIB),
        ("crates/rum-runtime/src/runtime", RUNTIME),
    ] {
        for (relative, expected) in files {
            let path = format!("{base}/{relative}.rs");
            let input = source
                .files
                .get(&path)
                .ok_or_else(|| format!("missing consumer evidence: {path}"))?;
            let current = local::hash([&path, input]);
            if current != *expected {
                stale.push(format!("{path} {expected} -> {current}"));
            }
        }
    }
    if !stale.is_empty() {
        return Err(format!("stale consumer evidence: {}", stale.join(", ")));
    }
    Ok(())
}

const STDLIB: &[(&str, &str)] = &[
    // Re-entry, borrow, immediate guest inputs and traced suspension transfers.
    ("option_consumers", "fnv1a64:0a93a58b73d5afea"),
    ("option_consumers/same_test", "fnv1a64:cc569c188a5b572b"),
    ("predicates/collections", "fnv1a64:af87bd807aad36e7"),
    (
        "predicates/collections/resume_frames",
        "fnv1a64:507951f7af5b162c",
    ),
    ("structure_ops/mod", "fnv1a64:b2ea6f0e7be6ee45"),
    ("structure_ops/ordering_sets", "fnv1a64:c13c1268b6e13a79"),
    (
        "structure_ops/ordering_sets/suspended",
        "fnv1a64:eadd01f9dece32d4",
    ),
    (
        "structure_ops/ordering_sets/resume_frames",
        "fnv1a64:526de77cae9bdbb4",
    ),
    // Both exact copies, their lifetimes, and the observers on both routes.
    ("strings/scripting/mod", "fnv1a64:48b6f797054cb5f0"),
    ("strings/scripting/text_shape", "fnv1a64:ba0e2f3977904aae"),
    ("strings/scripting/url", "fnv1a64:9b9516668ab1a681"),
    (
        "tests/retained_option_consumers",
        "fnv1a64:67f5d07bd245d166",
    ),
    (
        "tests/retained_option_consumers/live_source",
        "fnv1a64:0bee2ea6600967c7",
    ),
];

const RUNTIME: &[(&str, &str)] = &[
    // String slices, rule slots and the stored or constant defaults.
    ("expr_helpers", "fnv1a64:1de7ba397adfa5d3"),
    ("suspension/trace", "fnv1a64:91ca52376ebbf275"),
    ("options/core", "fnv1a64:ef1eadf6a48faf73"),
    ("options/defaults", "fnv1a64:b0f498f86798a2cd"),
    // The retained native snapshot, prefix, adoption and consumer handoff.
    ("accounting_mode/options", "fnv1a64:b74b49ccc432cfd4"),
    ("accounting_mode/options/buffer", "fnv1a64:0d15c2553e0734ba"),
    ("accounting_mode/options/driver", "fnv1a64:12c37627a9859597"),
    ("accounting_mode/retained", "fnv1a64:f33deefc180ea757"),
    ("accounting_mode/lease", "fnv1a64:30e54330bf5b7190"),
    // The VM terminal cursor, its roots and the active charge on entry.
    (
        "accounting_mode/options/terminal",
        "fnv1a64:0e9ec1e76390f3be",
    ),
    ("vm/reconstruct/library", "fnv1a64:04f91f8675260aa8"),
    ("vm/reconstruct/library/options", "fnv1a64:9bc1f8ccd4d0d994"),
    ("vm/machine/run", "fnv1a64:d101f77f1a0c50fe"),
    ("vm/resources", "fnv1a64:5461ab071797a15e"),
    // Per-occurrence capacity, session options and projected admission.
    (
        "debug_tools/resources/occurrence/expr",
        "fnv1a64:bde5df6ffc35cf0e",
    ),
    ("debug_tools/resources/memory", "fnv1a64:2b807a2cbdb05aa1"),
    (
        "debug_tools/resources/memory/session",
        "fnv1a64:177732872c6e046b",
    ),
    (
        "debug_tools/resources/constraints",
        "fnv1a64:7b2ef44e54ef2bfb",
    ),
];
