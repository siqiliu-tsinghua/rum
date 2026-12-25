//! Mutate copies of the same source and inputs consumed by the positive
//! gates. Match the intended diagnosis so a parse or build error cannot pass.
use super::catalog::{self, Sites};
use super::evidence::Sources;
use super::index::{self, Row};
use super::{Growth, check_installation, descriptors, installed, root, unique};
use std::fs;

const RULES: &str = "crates/rum-runtime/src/runtime/builtin_catalog/rules.rs";

fn changed(file: &str, before: &str, after: &str) -> String {
    let source = fs::read_to_string(root().join(file)).unwrap();
    assert_eq!(source.matches(before).count(), 1, "no unique mutation site");
    source.replacen(before, after, 1)
}

fn mutate(edit: impl FnOnce(&mut Vec<Row>, &mut Sites)) {
    let mut rows = index::rows();
    let mut sites = index::sites();
    edit(&mut rows, &mut sites);
    index::verify(&rows, &sites, descriptors::live());
}

#[test]
#[should_panic(expected = "unindexed Incremental ByteCount")]
fn newly_incremental() {
    mutate(|_, sites| sites.get_mut("ByteCount").unwrap().growth = Growth::Incremental);
}

#[test]
#[should_panic(expected = "removed Incremental Extract")]
fn removed_name() {
    mutate(|_, sites| {
        sites.remove("Extract");
    });
}

#[test]
#[should_panic(expected = "changed strategy for Extract")]
fn changed_strategy() {
    mutate(|_, sites| sites.get_mut("Extract").unwrap().growth = Growth::Delegated);
}

#[test]
#[should_panic(expected = "catalog handler for Extract")]
fn changed_handler() {
    let edited = changed(RULES, "Session::eval_extract,", "Session::eval_part,");
    mutate(|_, sites| {
        sites.retain(|_, site| !site.location.starts_with(RULES));
        catalog::read_file(RULES, &edited, sites);
    });
}

#[test]
#[should_panic(expected = "dispatch for Extract")]
fn changed_dispatch() {
    mutate(|_, sites| sites.get_mut("Extract").unwrap().dispatch = "SpecialForm");
}

#[test]
#[should_panic(expected = "feature-gated Incremental Extract")]
fn cfg_divergence() {
    mutate(|_, sites| sites.get_mut("Extract").unwrap().hash = true);
}

#[test]
#[should_panic(expected = "duplicate raw definition for Part")]
fn duplicate_definition() {
    let file = fs::read_to_string(root().join(RULES)).unwrap();
    catalog::read_file(RULES, &file, &mut index::sites());
}

#[test]
#[should_panic(expected = "unindexed constructor")]
fn hidden_constructor() {
    let file = fs::read_to_string(root().join(RULES)).unwrap();
    let extra = r#"#[cfg(any())] const EXTRA: BuiltinSpec =
        BuiltinSpec::new("Extra", "", MemoryGrowthContract::Incremental);"#;
    catalog::read_file(RULES, &(file + extra), &mut Sites::new());
}

#[test]
#[should_panic(expected = "duplicate definition for Extract")]
fn duplicate_compiled_spec() {
    let spec = unique(installed().registered_builtin_specs())["Extract"];
    unique([&spec, &spec].into_iter());
}

#[test]
#[should_panic(expected = "installed route for Extract")]
fn substituted_installed_handler() {
    let mut s = installed();
    let original = unique(s.registered_builtin_specs());
    let mut spec = original["Extract"];
    spec.handler = original["Part"].handler;
    s.register_builtin(spec);
    check_installation(&original, &unique(s.registered_builtin_specs()));
}

fn vm_change(before: &str, after: &str) {
    let source = changed(descriptors::ROUTES, before, after);
    let routes = descriptors::compile(&source);
    index::verify(&index::rows(), &index::sites(), &routes);
}

#[test]
#[should_panic(expected = "VM descriptor for Array")]
fn changed_owner() {
    vm_change(
        "Owner::Feedback, super::catalog::CURSORS",
        "Owner::Native, super::catalog::CURSORS",
    );
}

#[test]
#[should_panic(expected = "VM descriptor for Extract")]
fn changed_build_or_issue() {
    vm_change(r#""Part" | "Extract" | "FromXml""#, r#""Part" | "FromXml""#);
}

#[test]
#[should_panic(expected = "VM descriptor for Fold")]
fn changed_opcode() {
    vm_change(
        r#"(Owner::Feedback, "Fold")"#,
        r#"(Owner::Feedback, "FoldList")"#,
    );
}

#[test]
#[should_panic(expected = "VM descriptor for Print")]
fn changed_primitive() {
    vm_change(r#"| "Print""#, "");
}

#[test]
#[should_panic(expected = "review dispatch branch at crates/rum-stdlib/src/vm_cursors.rs:9 start")]
fn hidden_dispatch_branch() {
    let file = "crates/rum-stdlib/src/vm_cursors.rs";
    let edited = changed(
        file,
        r#"b"Array" | b"Outer""#,
        r#"b"Array" if args.is_empty() => crate::functional_ops::vm_array(s, name, args),
        b"Array" | b"Outer""#,
    );
    let mut sources = Sources::default();
    sources.insert(file, edited);
    index::check_branches(&mut sources);
}

#[test]
#[should_panic(expected = "unindexed Incremental Extract")]
fn missing_row() {
    mutate(|rows, _| rows.retain(|row| row.name != "Extract"));
}

#[test]
#[should_panic(expected = "duplicate construction row")]
fn duplicate_row() {
    mutate(|rows, _| rows.push(rows[0].clone()));
}

#[test]
#[should_panic(expected = "no construction certificate for Extract")]
fn pending_to_covered() {
    mutate(|rows, _| rows.iter_mut().find(|r| r.name == "Extract").unwrap().state = "Covered");
}

fn extract() -> Row {
    index::rows()
        .into_iter()
        .find(|r| r.name == "Extract")
        .unwrap()
}

fn check(row: Row) {
    index::check_witness(&row, &mut Sources::default());
}

#[test]
#[should_panic(expected = "missing evidence file for Extract G")]
fn missing_file() {
    check(Row {
        witness: "crates/rum-runtime/src/absent.rs:1",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "empty evidence for Extract G")]
fn empty_evidence() {
    check(Row {
        witness: " ",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "empty evidence for Extract G")]
fn empty_anchor() {
    check(Row {
        anchor: "",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "stale evidence for Extract G")]
fn stale_line() {
    check(Row {
        witness: "crates/rum-runtime/src/runtime/kernel_data/structure_data/selectors.rs:248",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "wrong evidence function for Extract G")]
fn wrong_function() {
    check(Row {
        function: "eval_part",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "review construction witness for TakeList G")]
fn wrong_name_at_valid_site() {
    check(Row {
        name: "TakeList",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "review construction witness for Extract B?")]
fn changed_finding() {
    check(Row {
        finding: "B?",
        ..extract()
    });
}

#[test]
#[should_panic(expected = "review construction witness for Extract G")]
fn hidden_growth_branch_with_unchanged_anchor() {
    let row = extract();
    let (file, _) = row.witness.rsplit_once(':').unwrap();
    let edited = changed(
        file,
        "for selectors in &position_spec.position_specs {",
        "for selectors in &position_spec.position_specs { if !items.is_empty() { continue; }",
    );
    let mut sources = Sources::default();
    sources.insert(file, edited);
    index::check_witness(&row, &mut sources);
}
