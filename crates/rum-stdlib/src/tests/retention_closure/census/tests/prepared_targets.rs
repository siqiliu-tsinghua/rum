use super::{BTreeMap, BTreeSet, Kind, regions, source};

#[test]
fn vm_prepared_target_retention_edges_are_inventoried() {
    // The options frontier stops at dynamic dispatch. Enumerate the local
    // instructions, target operations, and installed association driver too.
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    let mut part_targets = BTreeSet::from([
        "::admit_association_part",
        "::finish_part_assignment",
        "::part_assignment::plan::resolve",
        "::part_assignment::plan::selector_key",
        "::part_assignment::plan::Entry::visit",
        "::part_assignment::plan::Entry::valid",
        "::part_assignment::plan::Entry::entries",
        "::part_assignment::plan::Plan::apply",
        "::part_assignment::plan::Plan::replace",
        "::part_assignment::plan::Plan::copy_sibling",
        "::current_part_held_update_value",
        "::prepare_held_association",
        "::part_assignment::held::direct::read",
        "::part_assignment::held::HeldPart::direct_key",
        "::rebuild_structural_target",
        "::association_lvalue_has_valid_direct_proof",
        "::build_held_update",
        "::part_assignment::held::groups::select",
        "::part_assignment::held::groups::rebuild",
        "::part_assignment::held::HeldPart::store",
        "::part_assignment::held::HeldPart::evaluated_target",
        "::held_span",
        "::span_bounds",
        "::part_assignment::association::canonical_association_rules",
        "::part_assignment::association::flat_distinct",
        "::rebuild_budget::Budget::key_set",
        "::AssociationWriteIndex::try_build",
        "::try_direct_positional_part_assignment",
        "::try_direct_association_rule_update",
    ]);
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/runtime/vm/prepared/")
            || path.ends_with("/vm/guest/build.rs")
                && [
                    "::plan_argument",
                    "::append_argument",
                    "::generated_call",
                    "::pack_arguments",
                ]
                .iter()
                .any(|suffix| f.id.ends_with(suffix))
            || path.ends_with("/definition_lhs_preparation/vm.rs")
            || path.ends_with("/definitions/definition_updates.rs")
            || path.contains("/definitions/definition_updates/")
            || path.ends_with("/definitions/value_table_assignment.rs")
            || f.id.ends_with("::vm_recheck_upvalue")
            || path.ends_with("/definitions/incremental_append.rs")
            || path.ends_with("/definitions/incremental_mutation.rs")
            || f.id.ends_with("::resume_set_with_rhs")
            || f.id.ends_with("::finish_definition_assignment")
            || path.ends_with("/definitions/part_assignment.rs")
            || path.contains("/definitions/part_assignment/")
            || path.contains("/kernel_data/structure_data/selectors/")
                && [
                    "::held_span",
                    "::span_bounds",
                    "::parse_scalar_part_selector",
                    "::parse_atomic_part_spec",
                    "::parse_key_part_selector",
                    "::parse_span_part_spec",
                    "::single_endpoint_span_spec",
                    "::parse_span_endpoint",
                    "::parse_upto_span_endpoint",
                    "::resolve_positive_span_start",
                    "::resolve_positive_span_end",
                    "::resolve_negative_span_start",
                    "::resolve_negative_span_end",
                    "::resolve_upto_start_boundary",
                    "::resolve_upto_end_boundary",
                ]
                .iter()
                .any(|suffix| f.id.ends_with(suffix))
            || path.ends_with("/kernel_data/rebuild_budget.rs")
            || path.ends_with("/kernel_data/association_lvalue.rs")
            || path.ends_with("/kernel_data/association_data.rs")
            || path.contains("/kernel_data/association_data/")
            || path.ends_with("/model/cache.rs") && f.id.contains("::cache::Association")
            || f.id
                .ends_with("::exact_paths::normalize_structural_arg_position")
            || f.id.ends_with("::push_part_bounds_failure")
            || f.id.ends_with("::push_part_assignment_depth_failure")
            || path.ends_with("/associations/mutation/vm.rs")
            || f.id.ends_with("::vm_rule_children")
    }) {
        part_targets.retain(|suffix| !f.id.ends_with(suffix));
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C2 prepared target retention bodies={bodies} rejected={rejected:?}");
    assert!(
        part_targets.is_empty(),
        "untracked Part targets {part_targets:?}"
    );
    // 2026-12-12: P1's listener capture and child issue add seven RET002
    // sites on edited lines. In prepared_call, new and start, the cfg sites
    // also leave fifteen formerly resolved method calls rejected.
    // 2026-12-13: P3 checks structural targets at assignment admission
    // and shares three argument/identity helpers with Build. Include those
    // callees here too (net +10 RET002, +1 RET003).
    // P5: resolved applications, including the shared Build packer and
    // data-only guard. The restoration alternative survives argument waits.
    // P6: include the table owner, special Set and positional Part finishers,
    // incremental append and rollback helpers, and the prepared read plan.
    // P7: Recheck the installed special-form constructor before wrapper application.
    // P9: Track assignment ranges through target preparation and the typed answer.
    // D1 exposes VmValueTable::{start,resume,visit_capacity}. Removing
    // conditional module boundaries also resolves method calls in C2-C6.
    // 2026-12-15: D1 performance repairs change prepared assignment
    // rejection edges: boxed update/literal payloads and the literal commit
    // fast path net +11 RET002.
    // 2026-12-18: PVM13's direct dynamic Set RHS helper in prepared/literal.rs
    // adds one counted body and nets +31 RET002 and +1 RET003.
    // 2026-12-19: PVM20 splits the incremental mutation environment predicate
    // and adds a Part-only direct predicate (+2 bodies, rejected unchanged).
    // 2026-12-20: PVM28's generic CallSource completion parameter leaves the
    // prepared/literal.rs finish_call edge rejected (bodies stays 76, +1 RET002).
    // 2026-12-22: charging the stored item in incremental_append.rs adds two
    // RET002 sites, updated_args.last() and proof.update_arg(...).
    // Settled prepared returns add one body, 20 RET002 sites and one RET003.
    // Q5 replaces the old positional finisher and inventories the shared
    // Part plan, association drivers, budget, index and diagnostics.
    // One old body retired, 124 added. Net +14 RET001, +938 RET002, +14 RET003.
    // Held Part updates cover the complete operation and resume paths, value
    // groups, indexed reads and writes, and held_span. Net +88 bodies,
    // +8 RET001, +752 RET002 and +21 RET003.
    // Reconstructing the evaluated Part for append/prepend refusals adds
    // HeldPart::evaluated_target and seven RET002 sites.
    // The Part and budget modules gained three ReplacePart helpers.
    // Follow held_span into span_bounds to retain all its checks.
    // Net +4 bodies, +52 RET002.
    assert_eq!(bodies, 293);
    assert_eq!(
        rejected,
        // Literal updates retain the resolved operation head through dispatch.
        BTreeMap::from([(Kind::RET001, 31), (Kind::RET002, 2825), (Kind::RET003, 95)])
    );
}
