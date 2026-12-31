use super::{BTreeMap, BTreeSet, Kind, regions, source};

#[test]
fn vm_reconstruction_and_comparison_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/vm/reconstruct/")
            || path.ends_with("/vm/comparison.rs")
            || f.id.ends_with("::vm_orderless_choices")
            || f.id.ends_with("::vm_orderless_partition")
            || f.id.ends_with("::build_orderless_partition")
            || path.ends_with("/definitions/application/fast_match.rs")
            || path.contains("/vm_cursors")
            || path.ends_with("/vm_local.rs")
            || path.ends_with("/associations/vm.rs")
            || (path.ends_with("/associations/resumable.rs")
                && (f.id.ends_with("::one_or_two_argument_count_message")
                    || f.id.ends_with("::one_to_three_argument_count_message")))
            || path.ends_with("/associations/missing/vm.rs")
            || path.ends_with("/functional_ops/apply_map/vm.rs")
            || path.ends_with("/accounting_mode/options/terminal.rs")
            || path.ends_with("/namespace_tools/names/options.rs")
            || path.ends_with("/package_tools/persist_options.rs")
            || f.id.ends_with("::vm_average")
            || f.id.ends_with("::vm_head_call")
            || f.id.ends_with("::system_option_bool")
            || f.id.ends_with("::merged_option_exprs_for_system_symbol")
            || f.id.ends_with("::eval_persist_package_state")
            || path.ends_with("/aggregate/vm.rs")
            || path.ends_with("/key_collections/vm.rs")
            || path.ends_with("/collection_stats/vm.rs")
            || path.ends_with("/arrays/vm.rs")
            || path.ends_with("/generators/vm.rs")
            || path.ends_with("/strings/vm.rs")
            || f.id.ends_with("::vm_key_group_by_groups")
            || f.id.ends_with("::vm_report_invalid_association_map_value")
            || f.id.ends_with("::vm_positive_usize")
            || f.id.ends_with("::batch_step")
            || f.id.ends_with("::vm_uncompress")
            || f.id.ends_with("::vm_uncompress_options")
            || path.ends_with("/iterative/vm.rs")
            || path.ends_with("/replace/vm.rs")
            || path.ends_with("/lookup/vm.rs")
            || path.ends_with("/grouping/vm.rs")
            || path.ends_with("/targeted_map/vm.rs")
            || path.ends_with("/collections/vm.rs")
            || path.ends_with("/predicates/collections/matrix.rs")
            || path.ends_with("/option_consumers/same_test.rs")
            || f.id.ends_with("::merged_same_test_groups")
            || path.ends_with("/ordering/vm.rs")
            || path.ends_with("/schema/vm.rs")
            || path.ends_with("/patterns/vm.rs")
            || path.ends_with("/ordering_sets/vm.rs")
            || path.ends_with("/ordering_sets/vm_set.rs")
            || path.ends_with("/structure_ops/vm_count.rs")
            || (path.ends_with("/resumable_merge_sort.rs") && f.id.contains("::vm::"))
            || f.id.contains("::vm_option_snapshot")
            || f.id.contains("::vm_replace_")
            || f.id.contains("::vm_repeated_")
            || f.id.contains("::vm_confirm_match_")
            || [
                "::install_vm_array_plan",
                "::install_vm_cursor_driver",
                "::prepared_control",
                "::if_branches",
                "::compound_items",
                "::vm_visit_capacity",
                "::vm_capacity",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C4 cursor retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-10: the typed-blank matcher constructor added two bodies in
    // vm/reconstruct/matching.rs (compile_prepared_pattern and
    // prepared_blank_matcher) and their edges: RET002 +8, RET003 +2.
    // 2026-12-10: the unchanged-suffix rebuild (vm/reconstruct/rewrite.rs)
    // and the in-place exact leaf (vm/reconstruct/mod.rs) add RET002 +13.
    // 2026-12-11: the cached Boolean symbol closure in vm/reconstruct/mod.rs
    // adds its capture edges: RET002 +7.
    // 2026-12-11: the reserved rewrite expansion (vm/reconstruct/rewrite.rs)
    // adds its selected-mask filter body and the capacity check: body +1,
    // RET002 +30.
    // 2026-12-11: the resident collection walk (vm/reconstruct/collect.rs)
    // folds the three moving phases into walk_collect: body +1, RET002 +25.
    // 2026-12-12: the c14 H3 exact matcher (vm/reconstruct/exact.rs) adds
    // six bodies and their edges: RET002 +46, RET003 +2 (its c14 workspace
    // run was blocked).
    // The resident Replace domain and its checked turn add seven bodies in
    // rewrite/resident.rs. Include their rejections and the dispatch and
    // qualification callers (RET002 +107, RET003 +4); unobserved stays in C5.
    // 2026-12-12: P1's driver installation, cursor issue hooks and resident
    // route check add 16 and retire seven RET002 sites on edited spans.
    // Six retained calls in Reconstruction::start also stop resolving.
    // 2026-12-13: P3's definition miss continuation, pattern child
    // preparation, string bounds diagnostic and prepared_control (formerly
    // prepared_if) with compound_items add one body and 53 RET002.
    // P5: transfer the parked application on a definition miss, consume it
    // on a hit and charge its allocation in Reconstruction (+3 RET002).
    // P6: include the lazy partition constructor and structural definition
    // decisions alongside the scoped guards, checked answers, defaults and retry cursors.
    // P7: Include the installed tail builders, target traversal and option readers.
    // P8 includes the memory observation on a definition miss.
    // P9: Keep candidate identities across matcher and selected RHS cursors.
    // P10 includes the keyed sort diagnostic and both count formatters.
    // 2026-12-15: D1 performance repairs change reconstruction edges:
    // boxed work/delete payloads net +10 RET002 and +1 RET003.
    // 2026-12-17: PVM6's prepared atom-Blank scan adds PreparedBlank::new and
    // PreparedBlank::matches, and splits prepared_blank_constraint out of
    // prepared_blank_matcher: body +3, RET002 +17, RET003 +1.
    // 2026-12-17: PVM8's plain atom-list stability shortcut and direct
    // Nothing scan in eval_core/stability.rs add RET002 +12.
    // 2026-12-18: PVM15's resident unchanged-root shortcut adds one body in
    // rewrite/resident.rs and one checked call in rewrite.rs: body +1,
    // RET002 +62, RET003 +2.
    // 2026-12-18: PVM16's exact-literal string scan adds single_exact_literal
    // and scan_after_all_rules_failed in strings/patterns/vm.rs: body +2,
    // RET002 +54.
    // 2026-12-19: PVM24's DeleteCases traversal adds pattern, step_blank,
    // step_inner, leaf_step and unchanged_flat_call in delete/iterative/vm.rs:
    // body +5, RET002 +55, RET003 +3.
    // 2026-12-19: PVM25's direct exact MatchQ path adds plain_call_atom_args
    // and exact_atom_equal in exact.rs plus capture sites in start/prepare/
    // MatchPrepared: body +2, RET001 +1, RET002 +34, RET003 +1.
    // 2026-12-19: PVM26's borrowed subvalue admission adds Scan::enter,
    // Candidate::admit and free admit and moves the scan rejection gate:
    // body +3, RET002 +8.
    // 2026-12-20: PVM29's guarded StringReplace validates rule shapes before
    // option reads and matches exact literals per rule in strings/patterns/
    // vm.rs: validate_replacement_rules and match_rule add body +2, RET002 +11.
    // 2026-12-20: PVM31's current-subvalue binding reuse adds
    // definitions/hit.rs Subvalue::new and deliver plus the Admission/Next
    // scan plumbing in definitions.rs: body +2, RET002 +40, RET003 +3.
    // 2026-12-20: PVM32's exact-match cursor joins add exact.rs stack_limits,
    // join_next and issue_operand and rework advance_turn/start/prepare:
    // body +3, RET002 +18.
    // 2026-12-20: Wave 2's ordered matcher adds arguments.rs::suffix and
    // matching.rs::visit_arg_storage in vm/reconstruct/ (body +2, RET001 +1,
    // RET002 +15).
    // 2026-12-20: Wave 3's KeyValuePattern cursor adds nine bodies in
    // vm/reconstruct/keys.rs and two collection helpers in all_matches.rs.
    // The trail and bitmap replace the eager choices vector and its per-rule
    // vec! (body +11, RET001 +1, RET002 +96, RET003 -1).
    // 2026-12-20 Wave 4 adds seven bodies in vm/reconstruct/rewrite/scan.rs
    // (RET002 +65, RET003 +2). Plan::Linear replaces a Vec constructor
    // (RET001 -1). The rewrite step, capacity walk and vm_replace_depth
    // counter contribute +10, -6 and +3 RET002 respectively.
    // Selection cursors and binding positions add 17 bodies, 2 RET001, 191 RET002 and 9 RET003.
    // Building the optional pattern list in one pass adds two RET002 and removes one RET003.
    // Matching the borrowed name bytes in vm_cursors::start adds one RET002 for as_bytes.
    // Shared ReplacePart planning removes 21 RET002 sites in Part::advance
    // and adds six (four uses of ?, Positions::Exact and Result::map).
    // ReplaceAt adds three uses of ? in rewrite_step for planning, reading
    // and storing a value through the budgeted path helpers.
    // SameTest cursor projection and side copies add two bodies. Include
    // the shared suffix and matrix helpers and the grouped reader in this
    // frontier as well (17 more bodies). Moving the nested vec! allocation
    // into the row builder yields one fewer RET003 overall. The combined
    // change adds one RET001 and 157 RET002.
    assert_eq!(bodies, 305);
    assert_eq!(
        rejected,
        BTreeMap::from([
            (Kind::RET001, 49),
            (Kind::RET002, 3864),
            (Kind::RET003, 100)
        ])
    );
    // The inherent-method census stops at trait dispatch. Discover the
    // implementations that a saved cursor and its ordered batch plan can call.
    let mut cursors = BTreeSet::new();
    let mut plans = BTreeSet::new();
    for (_, text, _, _) in source.trait_impls.iter() {
        let block: syn::ItemImpl = syn::parse_str(text).unwrap();
        let Some((_, path, _)) = &block.trait_ else {
            continue;
        };
        let Some(segment) = path.segments.last() else {
            continue;
        };
        let is_plan = segment.ident == "Plan" && path.segments.len() == 1;
        if !is_plan && segment.ident != "Cursor" {
            continue;
        }
        let syn::Type::Path(owner) = *block.self_ty else {
            panic!("non-nominal VM cursor")
        };
        let name = owner.path.segments.last().unwrap().ident.to_string();
        let methods: BTreeSet<_> = block
            .items
            .iter()
            .filter_map(|i| match i {
                syn::ImplItem::Fn(f) => Some(f.sig.ident.to_string()),
                _ => None,
            })
            .collect();
        if is_plan {
            assert_eq!(
                methods,
                BTreeSet::from(["call".into(), "finish".into(), "visit_capacity".into()]),
                "{name}"
            );
            assert!(plans.insert(name));
            continue;
        }
        assert_eq!(
            methods,
            BTreeSet::from(["advance".to_owned(), "visit_capacity".to_owned()]),
            "{name}"
        );
        assert!(cursors.insert(name));
    }
    assert_eq!(
        plans.into_iter().collect::<Vec<_>>(),
        [
            "ArrayEvalState",
            "Fill",
            "Keys",
            "OuterEvalState",
            "StringApplyEvalState",
            "TensorCallbackEvalState",
            "Windows"
        ]
    );
    assert_eq!(
        cursors.into_iter().collect::<Vec<_>>(),
        [
            "Batch",
            "Bounds",
            "Compression",
            "Counts",
            "DuplicateFreeSameTestState",
            "Heads",
            "Keys",
            "Lex",
            "Lookup",
            "Map",
            "MergeSortState",
            "NamesOptionRead",
            "Options",
            "OrderedQComparatorState",
            "Padding",
            "Realize",
            "SameTestMatrixState",
            "Scan",
            "Schema",
            "SetSameTestState",
            "Strings",
            "Target",
            "Terminal",
            "Transform",
            "Tree",
            "Values",
            "Wrap",
        ]
    );
}
