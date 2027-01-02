//! Keep the cold construction evidence separate from the ordinary Extract
//! witness. These pins require review even if a temporary collection is
//! allocated and dropped before the first recorded attempt.
use super::super::{evidence::Sources, root};
use proc_macro2::{TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path};

const SELECTED: &str =
    "crates/rum-runtime/src/runtime/kernel_data/structure_data/selectors/accounted/selected.rs";

fn verify(source: String) {
    let mut sources = Sources::default();
    sources.insert(SELECTED, source);
    let mut seen = BTreeSet::new();
    for row in include_str!("selected.tsv").lines().skip(1) {
        let [line, function, anchor, pin]: [&str; 4] =
            row.split('\t').collect::<Vec<_>>().try_into().unwrap();
        assert!(seen.insert(function));
        let site = format!("{SELECTED}:{line}");
        assert_eq!(
            sources.pin("selected Extract", &site, function, Some(anchor)),
            pin,
            "review selected Extract {function}"
        );
    }
    assert_eq!(seen.len(), 14);
}

fn selected() -> String {
    fs::read_to_string(root().join(SELECTED)).unwrap()
}

#[test]
fn selected_witnesses_are_current() {
    verify(selected());
}

#[test]
#[should_panic(expected = "review selected Extract restricted_positions")]
fn temporary_plan_before_the_observed_owner() {
    verify(selected().replace(
        "let len = ordinary_list(source)?.len();",
        "let len = ordinary_list(source)?.len(); let _ = args.to_vec();",
    ));
}

#[test]
#[should_panic(expected = "review selected Extract run_selected_extract")]
fn allocating_parse_before_the_selected_push() {
    let before = "let Some(positions) = restricted_positions(args)";
    let mutation = format!("let _ = parse_extract_position_spec(&args[1]); {before}");
    verify(selected().replace(before, &mutation));
}

// Account for every mention, including imports, aliases and tokens in macros.
// In particular neither another mint in a private child module nor a new
// write in an unlisted method is covered by an existing dispatch anchor.
const NAMES: &[&str] = &[
    "StockCore",
    "BuildProof",
    "ExtractSelection",
    "stock_extract",
    "mark_stock_extract",
    "clear_stock_extract",
    "has_stock_extract",
    "matches_stock_extract",
    "vm_bindings_vacant",
    "vm_stock_core_untouched",
    "install_stock_core",
    "fresh_standard_state",
    "request_admitted",
    "prepare_standard_core",
    "run_selected_extract",
    "eval_extract_positions",
    "extract_selection_failed",
];

fn uses(tokens: TokenStream, names: &mut Vec<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => uses(group.stream(), names),
            TokenTree::Ident(ident) => {
                let raw = ident.to_string();
                let name = raw.strip_prefix("r#").unwrap_or(&raw);
                if NAMES.contains(&name) {
                    names.push(name.to_string());
                }
            }
            _ => (),
        }
    }
}

fn collect(base: &Path, dir: &Path, result: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(base, &path, result);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = fs::read_to_string(&path).unwrap();
            if NAMES.iter().any(|name| source.contains(name)) {
                let mut names = vec![];
                uses(source.parse().unwrap(), &mut names);
                if !names.is_empty() {
                    let file = path
                        .strip_prefix(base)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .replace('\\', "/");
                    result.insert(file, names.join(" "));
                }
            }
        }
    }
}

#[test]
fn only_reviewed_modules_handle_the_private_authority() {
    let base = root().join("crates/rum-runtime/src/runtime");
    let mut actual = BTreeMap::new();
    collect(&base, &base, &mut actual);
    let crates = root().join("crates");
    collect(&crates, &crates.join("rum-stdlib/src"), &mut actual);
    // Keep the original handler's generic body dormant for the armed mode.
    // Both the fresh path and the pilot must enter the charged implementation.
    let ordinary = "kernel_data/structure_data/selectors.rs";
    let source = fs::read_to_string(base.join(ordinary)).unwrap();
    assert!(source.contains("self.eval_extract_positions::<false>(head, args)"));
    let model = fs::read_to_string(base.join("model/session.rs")).unwrap();
    assert!(model.contains("pub(in crate::runtime) request_admitted: bool,"));
    let expected = [
        (
            "accounting_mode/extract.rs",
            "run_selected_extract ExtractSelection",
        ),
        (
            "accounting_mode/mod.rs",
            "BuildProof ExtractSelection BuildProof matches_stock_extract run_selected_extract ExtractSelection",
        ),
        (
            "debug_tools/resources/occurrence/schema.rs",
            "request_admitted",
        ),
        (
            "kernel_data/structure_data/selectors/accounted/selected.rs",
            "run_selected_extract ExtractSelection",
        ),
        (
            ordinary,
            "eval_extract_positions eval_extract_positions extract_selection_failed \
             extract_selection_failed extract_selection_failed",
        ),
        ("model/session.rs", "request_admitted"),
        ("rum-stdlib/src/lib.rs", "prepare_standard_core"),
        ("session/binary_snapshot/mod.rs", "clear_stock_extract"),
        (
            "session/session_requests/batch.rs",
            "request_admitted request_admitted",
        ),
        (
            "session/session_requests/eval.rs",
            "request_admitted request_admitted",
        ),
        (
            "session/session_state.rs",
            "request_admitted StockCore install_stock_core mark_stock_extract StockCore prepare_standard_core \
             fresh_standard_state vm_bindings_vacant install_stock_core vm_stock_core_untouched \
             fresh_standard_state request_admitted install_stock_core",
        ),
        (
            "tests/session_memory.rs",
            "request_admitted request_admitted",
        ),
        (
            "tests/session_requests/admission.rs",
            "request_admitted request_admitted prepare_standard_core request_admitted \
             request_admitted request_admitted prepare_standard_core prepare_standard_core \
             request_admitted request_admitted prepare_standard_core request_admitted \
             prepare_standard_core request_admitted prepare_standard_core prepare_standard_core \
             prepare_standard_core request_admitted",
        ),
        ("vm/dispatch.rs", "BuildProof BuildProof BuildProof"),
        ("vm/guest/build.rs", "BuildProof BuildProof BuildProof"),
        ("vm/guest/mod.rs", "BuildProof"),
        (
            "vm/oracle/growth/tests/production/dispatch.rs",
            "has_stock_extract",
        ),
        ("vm/profile/ranges.rs", "BuildProof BuildProof BuildProof"),
        (
            "vm/routes.rs",
            "stock_extract stock_extract stock_extract vm_bindings_vacant vm_stock_core_untouched \
             has_stock_extract mark_stock_extract StockCore stock_extract stock_extract \
             clear_stock_extract stock_extract has_stock_extract stock_extract matches_stock_extract stock_extract",
        ),
        (
            "vm/routes/origin.rs",
            "stock_extract has_stock_extract stock_extract BuildProof StockCore ExtractSelection \
             prepare_standard_core vm_bindings_vacant prepare_standard_core prepare_standard_core \
             prepare_standard_core prepare_standard_core prepare_standard_core",
        ),
        ("vm/routes/origin/replay.rs", "has_stock_extract"),
        (
            "vm/routes/origin/standard.rs",
            "request_admitted prepare_standard_core request_admitted request_admitted \
             prepare_standard_core prepare_standard_core stock_extract prepare_standard_core \
             request_admitted request_admitted prepare_standard_core prepare_standard_core \
             prepare_standard_core prepare_standard_core prepare_standard_core matches_stock_extract \
             matches_stock_extract matches_stock_extract matches_stock_extract",
        ),
        ("vm/routes/origin/storage.rs", "stock_extract"),
        ("vm/routes/registrations.rs", "clear_stock_extract"),
    ];
    assert_eq!(
        actual,
        expected
            .into_iter()
            .map(|(f, n)| (f.to_string(), n.to_string()))
            .collect(),
        "unreviewed origin or Build capability use"
    );
}
