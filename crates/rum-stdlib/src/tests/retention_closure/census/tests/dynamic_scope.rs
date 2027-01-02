use super::{BTreeMap, Kind, regions, source};

#[test]
fn vm_dynamic_scope_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut rejected = BTreeMap::new();
    let mut bodies = 0;
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/runtime/vm/scope/")
            || path.ends_with("/suspension/core/vm_wake.rs")
            || path.ends_with("/suspension/core/vm_resume.rs")
            || path.ends_with("/suspension/core/storage.rs")
            || path.ends_with("/suspension/core/queue.rs")
            || path.ends_with("/suspension/typed/entry.rs")
            || path.ends_with("/functional_ops/feedback/prepared.rs")
            || path.ends_with("/vm/boundary.rs")
            || path.ends_with("/vm/resources.rs")
            || path.contains("/runtime/vm/resources/")
            || path.ends_with("/vm/cycles.rs")
            || path.ends_with("/vm/stack.rs")
            || path.ends_with("/vm/frames.rs")
            || path.ends_with("/vm/control.rs")
            || path.ends_with("/vm/guest/definitions.rs")
            || f.id.ends_with("::eval_rewrite_data_builtin")
            || f.id.ends_with("::eval_catch_exceptions")
            || path.ends_with("/vm/dispatch.rs")
            || path.ends_with("/vm/pause.rs")
            || path.ends_with("/vm/profile.rs")
            || path.contains("/runtime/vm/profile/")
            || path.ends_with("/vm/trace.rs")
            || path.ends_with("/profiling/logical/vm.rs")
            || path.ends_with("/profiling/vm_timing.rs")
            || f.id.ends_with("::vm_epoch")
            || f.id.ends_with("::vm_park")
            || f.id.ends_with("::vm_retain")
            || f.id.ends_with("::vm_resume_segment")
            || path.ends_with("/vm/machine.rs")
            || path.contains("/runtime/vm/machine/")
            || path.ends_with("/vm/bytecode/feedback.rs")
            || path.ends_with("/vm/bytecode/guards.rs")
            || path.ends_with("/vm/feedback.rs")
            || path.ends_with("/vm/routes.rs")
            || path.ends_with("/vm/guest/build.rs")
            || path.ends_with("/vm/guest/mod.rs")
            || f.id.ends_with("::literal_data_eligible")
            || f.id.ends_with("::hold_literal_fixed_point")
            || path.ends_with("/test_report/vm.rs")
            || path.ends_with("/trace/vm.rs")
            || path.ends_with("/trace/filter/vm.rs")
            || path.ends_with("/confirmation/vm.rs")
            || path.ends_with("/control_data/status/vm.rs")
            || f.id.ends_with("::vm_finish_function_application")
            || f.id.ends_with("::vm_invalid_key_application")
            || f.id.ends_with("::invalid_callable_key_application")
            || f.id.ends_with("::vm_finish_render_message_text")
            || f.id.ends_with("::vm_assert_test")
            || f.id.ends_with("::vm_assert_finish")
            || f.id.ends_with("::vm_message")
            || path.ends_with("/exceptions/vm.rs")
            || (path.ends_with("/options/vm.rs") && !f.id.contains("::vm_option_snapshot"))
            || [
                "::eval_define_package",
                "::vm_define_package",
                "::vm_fault",
                "::call_unary",
                "::general_call",
                "::scoped_options_call",
                "::options_definition",
                "::vm_package_form",
                "::vm_once",
                "::vm_dialog_body",
                "::vm_names",
                "::vm_message",
                "::vm_finish_data",
                "::vm_set_options",
                "::vm_check_abort",
                "::vm_check_abort_body",
                "::vm_check_abort_explicit",
                "::vm_update_attributes",
                "::vm_finish_update_attributes",
                "::trace_active_vm_roots",
                "::wait_for_pause",
                "::resume_vm_slots",
                "::unwind_vm_worklist",
                "::insert_suspension_frame",
                "::insert_typed_erased_frame",
                "::begin_vm_pause",
                "::checkpoint_memory_proxy_bytes",
                "::append_value_slot",
                "::insert_vm_boundary",
                "::resume_context",
                "::evaluate_vm_request",
                "::assert_terminal_request_owners",
                "::resume_lone_vm",
                "::park_vm_caller_suffix",
                "::consume_receiver",
                "::vm_park",
                "::vm_resume_segment",
                "::vm_definition_timing_enabled",
                "::vm_builtin_timing_enabled",
                "::argument_range",
                "::record_range",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C3b dynamic scope retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-04: the literal fast path added counted VM bodies and edges:
    // the stability predicate guarding push_expression plus inert_data_head
    // in vm/guest/mod.rs, and the parked-verdict re-entry (symbol and inert
    // data) in vm/machine.rs.
    // 2026-12-05: scope-hosted literals added two bodies (hostable_literal
    // and push_expression_compiled in vm/guest/mod.rs) and their edges.
    // 2026-12-10: the counted-Do in-place literal re-arm adds
    // literal_rearm_hostable in vm/machine.rs and its rejected edges.
    // Iterator scope entry and owner transfer, with temporary emission in bytecode/iterator.rs.
    // Bounded dispatch and the operand-specific guest handlers are part of this frontier.
    // 2026-12-11: the canonical System-head reuse adds three helpers in
    // vm/guest/mod.rs (is_plain_system_symbol, normalized_call_head and
    // admit_system_name) and their rejected edges.
    // 2026-12-11: the resident named-Do re-arm calls the iterator binding
    // leave/enter from iteration/vm.rs: RET002 +3, RET003 +2.
    // 2026-12-12: rank 1's empty cycle-key check (vm/cycles.rs) and the
    // test-visible run boundary (vm/machine/probe.rs) add two bodies; the
    // checked literal turn and guest entry add edges: RET002 +8, RET003 +1.
    // Guarded integer entry, expansion, checked turns, shared return and live decline.
    // The checked List re-arm adds eight RET002 and one RET003 at delivery;
    // its selection, rebinding and observer predicate are inventoried in C5.
    // 2026-12-12: P1 replaces scope::admits with eight counted bodies:
    // admit_route, attributes_match, invoke_vm_handler, after_advance,
    // recheck_callers, check_waiting, literal_stable and test_observer_bytes.
    // drive_segment's listener Vec adds RET001; routed compilation/issue,
    // scope retirement and changed method resolution net +98 RET002, -1 RET003.
    // 2026-12-13: P2's native-return boundary, extension dispatch and
    // bindings witness add thirteen bodies and net +152 RET002, +4 RET003.
    // 2026-12-13: P3's structural dispatch, operand planning and scans,
    // including the Build, guard, binding and feedback callback modules:
    // Include literal_data_eligible at the stability boundary, for +50
    // bodies net. Their unresolved sites remain rejections.
    // P5: include Code and Held (frames and control), the callable key
    // diagnostic and its VM entry, application and primitive turns, inline
    // range guards, callback issue and transfer of displaced operand profiles
    // (including the proof that compact arguments have already run).
    // P6: after_stored and vm_check_upvalue replace four obsolete helpers
    // (require_stable_symbol, unguarded_target, supported_definition, user_rule).
    // P7: Cover the data entry points, borrowed machine, input preparation and Build.
    // P8 includes VM resources, stack and parked receiver transfers, native
    // insertion and request boundaries. Keep all their unresolved sites.
    // 2026-12-14: the resumed-pass depth fix adds Return::closing_prefix in
    // vm/machine/levels.rs, one counted body, +14 rejected RET002.
    // finish_call skips closed-data stability walks except Set completions,
    // which keep the proof for later incremental updates: +3 RET002, +1 RET003.
    // P9: Include all VM profiler modules and trace depth projection with the caller.
    // 2026-12-15: D1 performance repairs add sixteen counted bodies:
    // CycleHasher and its hasher methods (8), poll_guest_slow (1), and the
    // depth-check fast paths, enclosing_guest, native_frames_limit,
    // check_stack_at, check_stack_with_outer, check_stack_run,
    // check_stack_slow and publish_output_caller (7). Their rejected sites
    // net +154 RET002 and +3 RET003.
    // D2 counts the VM wake, mixed delivery, value-slot and typed entry
    // paths above. The two prepared-argument profile storage helpers and
    // their three unresolved calls retired with the argument producer.
    // 2026-12-16: the guarded plain-list own-value fast path adds two
    // counted bodies (plain_list_data/plain_list_argument) and three rejected
    // RET002 calls in callable; the helper and finish_call additions are +2.
    // 2026-12-17: canonical Hold hosting adds hostable_call_is_stable in
    // vm/guest/mod.rs and hold_literal_fixed_point at the stability boundary:
    // +2 counted bodies and +8 rejected RET002 edges.
    // 2026-12-17: the simple-blank MatchQ fast path in dispatch_prepared adds
    // five rejected RET002 edges in vm/guest/mod.rs.
    // 2026-12-17: the unary downvalue fast path for immediate literals and
    // typed blanks in vm/dispatch.rs nets +19 RET002 and +4 RET003 edges.
    // 2026-12-17: atom_block in vm/scope/bindings.rs adds one counted body,
    // +11 rejected RET002 edges and +1 RET003 edge.
    // 2026-12-17: the atom rule-symbol ReplaceAll fast path adds +4 rejected
    // RET002 edges; bodies stays 558.
    // 2026-12-17: canonical association literals and association argument fast
    // paths add stable_association_literal and flat_canonical_association_args
    // in vm/guest/mod.rs: bodies 560, RET002 +56, RET003 +2. Keeping the
    // literal proof inside the cache predicate adds +17 rejected RET002 edges.
    // 2026-12-17: PVM9's catalog builtin check in vm/routes.rs adds one
    // counted body and +10 rejected RET002 edges.
    // 2026-12-17: PVM10's literal-True own-guard fast path in
    // vm/guest/definitions.rs adds +16 rejected RET002 edges and +1 RET003
    // edge; bodies stays 561.
    // 2026-12-17: PVM11's Module body templates, trivial-blank Sow path and
    // atomic initializer scope skip add three counted bodies and net +88
    // rejected RET002, +3 RET001 and +3 RET003 edges.
    // 2026-12-17: PVM12's canonical Pattern/Blank stability proofs add +19
    // rejected RET002 edges; bodies stays 564.
    // 2026-12-18: PVM13's unstable-symbol push, module reclaim fast paths and
    // dollar-name byte scan net +30 RET002 and -1 RET001; bodies stays 564.
    // 2026-12-18: PVM14's literal numeric Plus/Total fast path adds one body
    // and net +36 RET002, +1 RET003 edges; bodies 564 -> 565.
    // 2026-12-18: PVM17's direct own-value body shortcut adds
    // direct_own_value_atom in vm/guest/definitions.rs and its delivery/entry
    // checks: bodies 565 -> 566, +55 RET002, +3 RET003 edges.
    // 2026-12-19: PVM19's guarded unary literal comparison path adds two
    // counted bodies in vm/dispatch.rs: bodies 566 -> 568, +63 RET002,
    // +1 RET001 and +2 RET003 edges.
    // 2026-12-19: PVM23's flat Block body template check adds flat_call_body
    // in vm/scope/bindings.rs: bodies 568 -> 569, +5 RET002 edges.
    // 2026-12-19: PVM27's borrowed completion comparison adds five bodies
    // (changed, compare_symbol_chain, atom_substitution_head,
    // finish_compared_call, in_native_segment): bodies 569 -> 574, +25 RET002.
    // 2026-12-20: PVM28 replaces finish_compared_call with a specialized
    // finish_call body, adds CallComparison::compare and a test-only
    // instantiation counter in Held::instantiate: bodies stays 574, +10 RET002.
    // 2026-12-20: PVM30's immediate single-held-atom Build adds build_needs_scan,
    // can_finish_held_atom and complete_build plus the run dispatch branch, and
    // moves the scanner's vm_build_spec resolution into complete_build:
    // bodies 574 -> 577, +29 RET002 and +2 RET003 edges.
    // 2026-12-21: the D-control debugger-epoch rework adds four counted
    // bodies in vm/pause.rs — close_debugger_epoch, seal_debugger_epoch,
    // mask_debugger_stops and restore_debugger_stops — and their rejected
    // sites plus the packed single-word trigger's CAS re-checks:
    // bodies 577 -> 581, +29 RET002 edges; RET001 and RET003 are unchanged.
    // The split VM turns and settled operands add 142 bodies, 16 RET001, 1846 RET002 and 50 RET003.
    // VM changes add 14 bodies, 1 RET001 and 38 RET002, and remove 1 RET003.
    // Two shared bytecode emitters remove six duplicate RET002 sites.
    // Returning the operand interval adds one length read in argument_range.
    // ReleaseHold adds finish_release, release_arity and the six VM helpers
    // stage, project, prepare, complete, resume and redirect.
    // Including their callers, the net change is +1 RET001, +79 RET002 and +3 RET003.
    // Q5 moves the identity comparison into stable_identity_attributes.
    // Its RET002 site moves with it. The number of rejected edges is unchanged.
    // Projecting settled operands through a held update adds three methods
    // on settled::application::HeldUpdate and 31 RET002 sites.
    // 2026-12-26: slice 1 moves the sealed private loop out of counted
    // eval_define_package into assign_sealed_private_symbols. C3b does not
    // inventory that helper, so its rejected sites leave this frontier.
    // The loop had 13 RET002 sites: the for-iterator, the `||` export test,
    // four method calls inside that test, source.name() at the mint,
    // rewrites.insert, Expr::Atom, Atom::Symbol, private_index.insert, and
    // name()/to_string(). allocate_sealed_symbol was a resolved inherent
    // call and was not counted. The counted body replaces the loop with one
    // resolved call and one `?` Try rejection. Net RET002 8040 -> 8028.
    // Bodies stay 751.
    // 2026-12-30: the Q3 lending work adds the two counted pause.rs bodies —
    // Session::with_lent_frame_roots and Session::release_lent_root_slots —
    // and their rejected sites plus the prepared.rs Arc cursor's, moving the
    // frontier to bodies 753, RET001 49, RET002 8056 and RET003 251. The
    // release body contributes the RET001 Vec::new and four RET002 sites; no
    // rejection retires and no mark or coverage is earned.
    // 2026-12-31: the saved FoldList retained-cursor session adds one
    // counted body (the driver-side cursor scope reached through the
    // prepared route's shared bodies) and eighteen RET002 sites on the
    // prepared and wake paths: bodies 753 -> 754, RET002 8056 -> 8074, with
    // RET001 and RET003 unchanged.
    // 2026-12-31. Get adds with_displaced_guest_bytes. The new body and
    // wake changes add eleven RET002 sites in total. No new mark is earned.
    // SameTest adds the clone projection, limit check and three scoped
    // admission operations under vm/resources. Count the five bodies and
    // all 41 additional RET002 sites without awarding a mark.
    // Loader keys add with_native_loader_keys, with_native_storage,
    // visit_unmetered_loaders and retirement_guard. Count all 31 new RET002 sites.
    // The stock Extract slot adds three bodies, three RET002 index sites
    // and a RET003 debug assertion. Fresh Build adds two dispatch and two
    // profile bodies. Count 20 more RET002 sites in dispatch, three in Build
    // and three net in profiling (seven move to profile_admitted_leaf).
    // The dispatch observer adds one RET003. No mark is earned.
    // Standard installation adds three route checks. Count two RET002 sites
    // in vm_bindings_vacant, four in vm_stock_core_untouched and three in
    // matches_stock_extract. These are two generation calls, two slot
    // indexes and five operators. No earlier rejection or mark changes.
    assert_eq!(bodies, 774);
    assert_eq!(
        rejected,
        BTreeMap::from([
            (Kind::RET001, 49),
            (Kind::RET002, 8195),
            (Kind::RET003, 253)
        ])
    );
}
