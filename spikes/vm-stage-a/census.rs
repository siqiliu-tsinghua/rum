//! Sizing projection for the local guest phases. Shared evaluator preparation
//! applies to every row. Rows with the same retained state are candidates for
//! one shared frame kind. Run with --nocapture for the complete list.

use std::collections::{BTreeMap, BTreeSet};

const CATALOG: &str =
    include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/catalog.tsv");
const EFFECTS: &str =
    include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/effects.tsv");
const C7: &str =
    include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-catalog-c7.tsv");

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Route {
    Instruction,
    GenericFrame,
    SynchronousRust,
    NewFrame,
}

// Prefer the obligation that requires retained state in a mixed row. A pure
// constructor can return guest work for the VM to dispatch. Option-only
// bodies can stay native if the VM evaluates the options at the original site.
fn project(name: &str, phases: &[(&str, &str)]) -> Option<(Route, &'static str)> {
    use Route::*;
    let has = |role| phases.iter().any(|&(r, _)| r == role);
    let only = |roles: &[&str]| phases.iter().all(|(role, _)| roles.contains(role));

    // P7 keeps the original delayed entry while its finite target cursor
    // waits for the predicate. Require exactly that phase.
    if name == "DeleteMissing" {
        return (phases == [("delayedPredicate", "Frame")]).then_some((
            GenericFrame,
            "finite target cursor with a pending delayed entry",
        ));
    }
    if phases.iter().any(|&(_, policy)| policy == "Boundary") {
        return Some((NewFrame, "retire input at a nested evaluation boundary"));
    }
    if matches!(name, "InputString" | "CompoundExpression") {
        return Some((Instruction, "read or sequence"));
    }
    if only(&["operand", "branch", "test"]) && (has("operand") || has("branch")) {
        return Some((Instruction, "conditional jumps and held branches"));
    }
    if matches!(name, "Map" | "Scan") {
        return Some((GenericFrame, "element cursor and collect/discard"));
    }
    if phases.iter().all(|&(_, policy)| policy == "Tail") {
        return Some((SynchronousRust, "return the tail expression to the VM"));
    }
    // The owners construct Function[...], Divide[Total[...], ...] or a
    // midpoint expression. The latter two forward the evaluated result unchanged.
    if matches!(name, "EchoFunction" | "Mean" | "Median") {
        return Some((SynchronousRust, "return a function or generated arithmetic"));
    }
    if only(&["defaultOption", "explicitOption"]) {
        return Some((SynchronousRust, "native body after VM option reads"));
    }
    if has("target") || has("lhsPreparation") {
        return Some((
            NewFrame,
            "prepared target, bindings and pending store or rule",
        ));
    }
    if name.starts_with("Lazy") || has("lazyConsumer") {
        return Some((NewFrame, "demand and partially consumed producer"));
    }
    if has("fileForms") {
        return Some((NewFrame, "source form cursor and package context"));
    }
    if has("bounds") || matches!(name, "For" | "While" | "Until") {
        return Some((NewFrame, "iteration variables and loop control exits"));
    }
    if matches!(name, "Sow" | "ConfirmQuiet" | "OptionValue" | "TestReport")
        || has("body") && !matches!(name, "Evaluate" | "ReleaseHold")
    {
        return Some((NewFrame, "dynamic scope, observation or nonlocal exit"));
    }
    if has("guard")
        || has("pattern")
        || has("rankPattern")
        || has("patternPreparation")
        || matches!(
            name,
            "ConformSchema"
                | "SchemaErrors"
                | "MapAt"
                | "SubsetMap"
                | "MergeNested"
                | "GroupBy"
                | "Lookup"
                | "Inner"
        )
    {
        return Some((
            NewFrame,
            "match or tree traversal with a pending reconstruction",
        ));
    }
    // Their catalog role is keyFunction. The three-argument forms also enter
    // sort_with_comparator after the key callback pass.
    if has("comparator") || has("sameTest") || matches!(name, "SortBy" | "KeySortBy") {
        return Some((
            NewFrame,
            "comparison cursors and partial ordering or membership",
        ));
    }
    if matches!(
        name,
        "Accumulate"
            | "AllTrue"
            | "AnyTrue"
            | "NoneTrue"
            | "Differences"
            | "Dot"
            | "FixedPoint"
            | "FixedPointList"
            | "Fold"
            | "FoldList"
            | "FoldPair"
            | "FoldWhile"
            | "LengthWhile"
            | "MatrixQ"
            | "Nest"
            | "NestList"
            | "NestWhile"
            | "NestWhileList"
            | "Select"
            | "SelectFirst"
            | "SelectPositions"
            | "SequenceFold"
            | "SequenceFoldList"
            | "TakeWhile"
            | "VectorQ"
    ) {
        return Some((
            NewFrame,
            "previous answer controls the next call or early exit",
        ));
    }
    if only(&[
        "callback",
        "keyFunction",
        "predicate",
        "arithmetic",
        "reducer",
        "delayedValue",
        "defaultOption",
        "explicitOption",
        "missingValue",
        "keyValue",
    ]) {
        return Some((
            GenericFrame,
            "ordered batches with native preparation and finish",
        ));
    }
    if only(&[
        "callback",
        "test",
        "body",
        "attributes",
        "optionSyntax",
        "propertyParameters",
        "propertyTemplate",
        "template",
        "request",
        "parsedAnswer",
        "parsedSource",
        "resultHead",
        "default",
        "delayedValue",
        "heldTarget",
        "key",
        "wrapper",
        "defaultOption",
        "explicitOption",
    ]) {
        return Some((
            GenericFrame,
            "staged operands or generated code in a call frame",
        ));
    }
    None
}

fn rows(tsv: &str) -> impl Iterator<Item = Vec<&str>> {
    tsv.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split('\t').collect())
}

#[test]
fn every_guest_callback_row_has_a_sizing_disposition() {
    let mut effects = BTreeMap::new();
    for r in rows(EFFECTS) {
        assert!(matches!(r[5], "Frame" | "Tail" | "Boundary"));
        assert!(effects.insert(r[0], (r[1], r[2], r[5])).is_none());
    }
    let mut routes = BTreeMap::new();
    for r in rows(C7) {
        assert!(routes.insert(r[0], r[1]).is_none());
    }
    let mut names = BTreeSet::new();
    let mut phases_seen = BTreeSet::new();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut totals = BTreeMap::<_, usize>::new();
    for row in rows(CATALOG).filter(|r| r[8] == "GuestEntries") {
        let name = row[0].strip_prefix("System`").unwrap();
        assert!(names.insert(name), "{name}");
        let mut phases = Vec::new();
        for entry in row[9].split(',') {
            let (owner, role, policy) = effects[entry];
            assert_eq!(owner, row[0]);
            assert!(phases_seen.insert(entry), "{entry}");
            phases.push((role, policy));
        }
        let (route, reason) =
            project(name, &phases).unwrap_or_else(|| panic!("unclassified {name}: {phases:?}"));
        let projected = format!("{route:?}");
        assert_eq!(routes.remove(name), Some(projected.as_str()), "{name}");
        groups.entry((route, reason)).or_default().push(name);
        *totals.entry(route).or_default() += 1;
    }
    for ((route, reason), names) in &groups {
        println!("{route:?} ({}) {reason}: {}", names.len(), names.join(", "));
    }
    println!(
        "{} guest rows, {} phases: {totals:?}",
        names.len(),
        phases_seen.len()
    );
    assert_eq!(phases_seen.len(), effects.len());
    assert!(routes.is_empty(), "stale C7 rows {routes:?}");
    // P7 added one generic frame and one phase to the 235 rows and 436 phases.
    assert_eq!((names.len(), effects.len()), (236, 437));
    assert_eq!(
        totals,
        BTreeMap::from([
            (Route::Instruction, 8),
            (Route::GenericFrame, 41),
            (Route::SynchronousRust, 37),
            (Route::NewFrame, 150),
        ])
    );
}

fn assert_ported_family(reason: &str, inventory: &str, count: usize) {
    let effects: BTreeMap<_, _> = rows(EFFECTS).map(|e| (e[0], (e[2], e[5]))).collect();
    let mut expected = BTreeMap::new();
    for r in rows(CATALOG).filter(|r| r[8] == "GuestEntries") {
        let name = r[0].strip_prefix("System`").unwrap();
        let phases: Vec<_> = r[9].split(',').map(|p| effects[p]).collect();
        if project(name, &phases) == Some((Route::NewFrame, reason)) {
            expected.insert(name, r[9]);
        }
    }
    let mut ported = BTreeMap::new();
    for row in rows(inventory) {
        assert_eq!(row.len(), 2);
        assert!(ported.insert(row[0], row[1]).is_none());
    }
    assert_eq!(ported, expected);
    assert_eq!(ported.len(), count);
}

#[test]
fn stage_c1_ports_every_feedback_row_and_phase_in_the_projection() {
    assert_ported_family(
        "previous answer controls the next call or early exit",
        include_str!(
            "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-feedback-c1.tsv"
        ),
        25,
    );
}

#[test]
fn stage_c2_ports_every_prepared_target_row_and_phase_in_the_projection() {
    assert_ported_family(
        "prepared target, bindings and pending store or rule",
        include_str!(
            "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-prepared-c2.tsv"
        ),
        24,
    );
}

#[test]
fn stage_c3b_ports_every_dynamic_scope_row_and_phase_in_the_projection() {
    assert_ported_family(
        "dynamic scope, observation or nonlocal exit",
        include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-scope-c3b.tsv"),
        29,
    );
}

#[test]
fn stage_c4_ports_match_reconstruction_and_comparison_with_the_local_readers() {
    assert_ported_family(
        "match or tree traversal with a pending reconstruction",
        include_str!(
            "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-reconstruction-c4.tsv"
        ),
        27,
    );
    assert_ported_family(
        "comparison cursors and partial ordering or membership",
        include_str!(
            "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-comparison-c4.tsv"
        ),
        21,
    );
    let gaps: Vec<_> = rows(include_str!(
        "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-local-c4.tsv"
    ))
    .collect();
    let effects: BTreeMap<_, _> = rows(EFFECTS).map(|e| (e[0], (e[2], e[5]))).collect();
    assert_eq!(
        gaps.iter().map(|r| r[0]).collect::<Vec<_>>(),
        ["ArrayQ.rankPattern", "If.test", "Switch.test"]
    );
    for row in gaps {
        let (name, _) = row[0].split_once('.').unwrap();
        let catalog = rows(CATALOG)
            .find(|r| r[0].strip_prefix("System`") == Some(name))
            .unwrap();
        let phases: Vec<_> = catalog[9].split(',').map(|p| effects[p]).collect();
        assert_eq!(format!("{:?}", project(name, &phases).unwrap().0), row[1]);
        assert_eq!(&row[2..4], ["OFF_PHASE", "PAIRED"]);
    }
}

#[test]
fn stage_c5_ports_every_loop_and_lazy_row_and_phase() {
    assert_ported_family(
        "iteration variables and loop control exits",
        include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-loop-c5.tsv"),
        7,
    );
    assert_ported_family(
        "demand and partially consumed producer",
        include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-lazy-c5.tsv"),
        10,
    );
}

#[test]
fn stage_c6_ports_every_package_and_retirement_row_and_phase() {
    assert_ported_family(
        "source form cursor and package context",
        include_str!("../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-package-c6.tsv"),
        4,
    );
    assert_ported_family(
        "retire input at a nested evaluation boundary",
        include_str!(
            "../../crates/rum-stdlib/tests/suspension_oracle/inventory/vm-retirement-c6.tsv"
        ),
        3,
    );
}
