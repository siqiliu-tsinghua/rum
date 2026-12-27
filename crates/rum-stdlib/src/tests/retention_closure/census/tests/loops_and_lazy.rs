use super::{BTreeMap, Kind, regions, source};

#[test]
fn vm_loop_and_lazy_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.ends_with("/vm/loops.rs")
            || path.ends_with("/vm/lazy.rs")
            || path.ends_with("/iteration/vm.rs")
            || path.ends_with("/vm/bytecode/iterator.rs")
            || path.ends_with("/vm/bytecode/reads.rs")
            || path.ends_with("/vm/bytecode/callbacks.rs")
            || path.ends_with("/vm/bytecode/branches.rs")
            || path.ends_with("/vm/bytecode.rs")
            || f.id.ends_with("::native_stack_headroom")
            || f.id.ends_with("::stack_bytes_remaining")
            || path.ends_with("/lazy/vm.rs")
            || path.contains("/lazy/vm/")
            || path.ends_with("/vm/guest/arithmetic.rs")
            || path.ends_with("/vm/guest/callable.rs")
            || path.ends_with("/kernel_data/functional_data.rs")
            || path.ends_with("/kernel_data/control_data/failsafe.rs")
            || path.ends_with("/vm/guest/rules15.rs")
            || path.ends_with("/vm/guest/operand15.rs")
                && (f.id.ends_with("::reserve_pushes") || f.id.ends_with("::unobserved"))
            || f.id.ends_with("::call_resolved_unary")
            || f.id.ends_with("::upvalue_tag_symbol_at_position")
            || f.id.ends_with("::vm_lazy_take_limit")
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C5 loop/lazy retention bodies={bodies} rejected={rejected:?}");
    // Include the recorded compiler queries, nested emission, and Program watermarks.
    // 2026-12-10: rearmable_literal in iteration/vm.rs adds one body and
    // its rejected edges.
    // 2026-12-11: the interior counted-Do transition adds interior_trip_due
    // and advance_interior in iteration/vm.rs: bodies +2, RET002 +5.
    // 2026-12-11: the resident named-Do re-arm adds named_trip_due and
    // rearm_named in iteration/vm.rs: bodies +2, RET002 +23, RET003 +1.
    // Ordinary and compact own-value constructors share the live catch lookup.
    // The selected rule-list read is reachable from the C5 own-value caller.
    // Its selection adds two RET002 (operator, Try) and one RET003 (matches!).
    // Include the new body (1/93/1) and the observer and growth helpers it
    // shares with operand delivery (9 + 10 RET002). All remain rejections.
    // named_list_due and the shared rearm_known_named add two bodies. The
    // List proof and factored call add 19 RET002 and one RET003 rejection.
    // 2026-12-12: P1 adds Traversal::name and removes lazy::admits. Route
    // selection, guarded block/iterator emission and callback issue add 57
    // and retire 24 RET002 on edited spans; eleven calls in emit_traversal,
    // loop start and apply_head change from resolved to rejected (+44 net).
    // 2026-12-13: P2's native-return and extension edges add four RET002.
    // 2026-12-13: P3's lazy Part tail, compound_items and other
    // callable/bytecode changes add two bodies, 40 RET002 and one RET003.
    // P5: include the syntax producers in functional_data and failsafe
    // reached from the callable tail, the literal operand, rule-binder and
    // nested call guards, and the shared tag position predicate. All
    // unresolved edges stay rejected.
    // P6: the named Slot and lexical binder decisions add one net RET002.
    // P7: Account for Scan selection and the installed iterator preflight.
    // P8 records the maximum source nesting during guest compilation.
    // P9: Include compiler ranges, compound items and their argument boundaries.
    // 2026-12-15: D1 performance repairs change loop/lazy edges:
    // the literal stability and frame-bound fast paths net +4 RET002.
    // 2026-12-16: the guarded stable-inert own-value fast path in
    // vm/guest/callable.rs adds three rejected RET002 calls; the callable body
    // count is unchanged.
    // 2026-12-17: the unary downvalue fast path in vm/dispatch.rs adds 18
    // rejected RET002 edges and 4 RET003 edges; bodies stays 170.
    // 2026-12-17: the atom rule-symbol ReplaceAll fast path adds three counted
    // bodies (rules15_list_args, rules15_pair, fast_replace_all_atom), 26
    // rejected RET002 edges and one RET003 edge.
    // 2026-12-17: PVM11's Module template compilation and fast instantiation
    // add +5 rejected RET002 edges; bodies stays 173.
    // 2026-12-18: PVM13's LocalEval opcode and held-instantiation fast head
    // set add +1 rejected RET002 edge; bodies stays 173.
    // 2026-12-18: PVM14's literal numeric Plus/Total fast path adds one body
    // and +31 rejected RET002 edges; bodies 173 -> 174.
    // 2026-12-18: PVM17's direct own-value body shortcut adds stored_symbol_body,
    // hosts_symbol_body, counted/named_symbol_trip_due, rearm_symbol_named and
    // Binding::rebind_clean in iteration/vm.rs: bodies 174 -> 180, +49 RET002
    // and +2 RET003 edges.
    // 2026-12-19: PVM18 shares the clean dynamic binding update in
    // rearm_known_named: +10 rejected RET002 edges; bodies stays 180.
    // 2026-12-19: PVM19 adds literal comparison completion in
    // vm/guest/arithmetic.rs and logic/comparison.rs: bodies 180 -> 181,
    // +9 RET002 and +1 RET003 edges; RET001 stays 22.
    // Iteration positions and lazy selection add three bodies. RET002 drops by two and RET003 gains one.
    // Shared iterator reentry removes three helpers. The loop and compiler edits remove 15 RET002 overall.
    // The operand interval removes an addition and moves one length read.
    // Explicit error propagation in argument removes one implicit Try site.
    // The native stack marker now lives in a shared helper. Keep its
    // six unresolved operations in this inventory with the caller.
    assert_eq!(bodies, 182);
    assert_eq!(
        rejected,
        BTreeMap::from([(Kind::RET001, 22), (Kind::RET002, 1636), (Kind::RET003, 67)])
    );
}
