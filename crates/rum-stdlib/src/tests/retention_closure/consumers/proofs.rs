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
    ("option_consumers/same_test", "fnv1a64:c321cb1742a67c99"),
    ("predicates/collections", "fnv1a64:81aab88dc8c68bef"),
    (
        "predicates/collections/resume_frames",
        "fnv1a64:58682e5155edc17c",
    ),
    ("structure_ops/mod", "fnv1a64:b2ea6f0e7be6ee45"),
    ("structure_ops/ordering_sets", "fnv1a64:721dbe8fc0fc177c"),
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
    // SameTest allocation, ownership transfer and independent controls.
    ("predicates", "fnv1a64:f878ae6e8f9bd8e6"),
    ("predicates/suspended_state", "fnv1a64:d1b54dec1db072e3"),
    ("predicates/collections/matrix", "fnv1a64:04ff85ad3cb3075f"),
    ("predicates/collections/vm", "fnv1a64:fce7344981ec5099"),
    ("vm_cursors/options", "fnv1a64:8d4fe150662d55c9"),
    (
        "structure_ops/ordering_sets/vm_set",
        "fnv1a64:59b58eb2fcfa0fad",
    ),
    (
        "predicates/collections/admission_tests",
        "fnv1a64:c9dc38f81e1056f6",
    ),
    (
        "predicates/collections/admission_tests/backing",
        "fnv1a64:d501ea230e54790a",
    ),
    (
        "predicates/collections/admission_tests/controls",
        "fnv1a64:50e469bb554908f8",
    ),
    (
        "predicates/collections/admission_tests/parked",
        "fnv1a64:52591f272851f7be",
    ),
    (
        "predicates/collections/admission_tests/routes",
        "fnv1a64:819524e6d7d385d9",
    ),
    ("tests/scoping_gensym_gc", "fnv1a64:bc54a651fcff101a"),
];

const RUNTIME: &[(&str, &str)] = &[
    // String slices, rule slots and the stored or constant defaults.
    ("expr_helpers", "fnv1a64:1de7ba397adfa5d3"),
    ("suspension/trace", "fnv1a64:4d360c3231f14ce9"),
    ("options/core", "fnv1a64:ef1eadf6a48faf73"),
    ("options/defaults", "fnv1a64:b0f498f86798a2cd"),
    // The retained native snapshot, prefix, adoption and consumer handoff.
    ("accounting_mode/options", "fnv1a64:0e0c9de385a897ad"),
    ("accounting_mode/options/buffer", "fnv1a64:0d15c2553e0734ba"),
    ("accounting_mode/options/driver", "fnv1a64:bd8403ed77640271"),
    ("accounting_mode/retained", "fnv1a64:a132472af4579917"),
    ("accounting_mode/lease", "fnv1a64:e8f1212cd0a21341"),
    // The VM terminal cursor, its roots and the active charge on entry.
    (
        "accounting_mode/options/terminal",
        "fnv1a64:535d86072bc3f73b",
    ),
    ("vm/reconstruct/library", "fnv1a64:fd1a9dd222c886ec"),
    ("vm/reconstruct/library/options", "fnv1a64:e8e15b49bf896357"),
    ("vm/machine/run", "fnv1a64:79f40f532c265218"),
    ("vm/resources", "fnv1a64:f243b506f1ad550d"),
    // Per-occurrence capacity, session options and projected admission.
    (
        "debug_tools/resources/occurrence/expr",
        "fnv1a64:bde5df6ffc35cf0e",
    ),
    ("debug_tools/resources/memory", "fnv1a64:4ddafcab74c7088b"),
    (
        "debug_tools/resources/memory/session",
        "fnv1a64:84083ba3e4e40331",
    ),
    (
        "debug_tools/resources/constraints",
        "fnv1a64:f38e168395a8743c",
    ),
    // SameTest allocation, ownership transfer and independent controls.
    ("accounting_mode/tests/options", "fnv1a64:2399600b5409974c"),
    ("vm/pause", "fnv1a64:9ddf6de15ce18a83"),
    ("vm/resources/same_test", "fnv1a64:60ac55fa60e0f18e"),
    ("vm/resources/tests/same_test", "fnv1a64:fb5733815bee1ca3"),
    (
        "vm/reconstruct/library/options/tests",
        "fnv1a64:0438ac94bcc31474",
    ),
    ("vm/oracle", "fnv1a64:5ad35584bb307abb"),
];
