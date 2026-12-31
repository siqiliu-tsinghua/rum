use super::{BTreeMap, Kind, regions, source};

#[test]
fn vm_package_and_retirement_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.ends_with("/builtins_context_loader/vm.rs")
            || path.ends_with("/builtins_context_loader/resume.rs")
            || path.ends_with("/session/guest_loading/vm.rs")
            || path.ends_with("/session/session_helpers/vm_capacity.rs")
            || f.id.ends_with("::visit_vm_capacity")
            || f.id.ends_with("::restore_vm_form")
            || path.ends_with("/debug_tools/monitor/vm.rs")
            || path.ends_with("/vm/retirement.rs")
            || [
                "::start_vm",
                "::finish_vm",
                "::vm_restore_references",
                "::restore_vm_trial",
                "::enable_vm_monitor_callbacks",
                "::dispatch_monitor_event",
                "::clear_vm_monitor_events",
                "::canonical_call_args",
                "::emit_list",
                "::start_load",
                "::vm_monitor_event",
                "::push_trace_with_depth",
                "::vm_trace_passes",
                "::vm_context_symbol",
                "::release_block",
                "::vm_witness_admitted",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C6 package/retirement retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-12: P1 moves input notification out of retire_child's frame
    // search. Its listener walk and direct-input marker net two RET002 and
    // one RET003 (the insert); the emit_list changes have zero net effect.
    // 2026-12-13: P2 extracts detach_above and adds the native return slot:
    // one body, two RET002 and one RET003.
    // 2026-12-13: P3 factors held List operands into emit_build (C3b).
    // The remaining emit_list has two fewer RET002 and one fewer RET003.
    // P7: Account for the ValueQ trial and suppression probes.
    // P8 includes guest form restoration and snapshot capacity walks
    // alongside the caller prefix and trial retirement edges.
    // P9: Retire live records and propagate the original abandonment reason.
    // D1 exposes EvaluationRollbackSnapshot::visit_vm_capacity.
    // 2026-12-15: D1 performance repairs change retirement edges:
    // the frame-bound and literal stability fast paths net -2 RET002.
    // 2026-12-17: PVM11's release_block template return and template capacity
    // walk add +5 rejected RET002 edges; bodies stays 63.
    // Retiring completed operands and frame positions adds four RET002 sites.
    // Swapping a borrowed module block back into its slot removes one RET002.
    // Ordered report capacity adds nine RET002 in the rollback visitor.
    // The two VM monitor paths now propagate writer errors (+2 RET002).
    // Loader keys add two accessors, two byte walks and two trial helpers.
    // They add 13 RET002 sites. File retirement, snapshot capacity and
    // the existing trial and detach paths add another eight on balance.
    assert_eq!(bodies, 69);
    assert_eq!(
        rejected,
        BTreeMap::from([(Kind::RET002, 527), (Kind::RET003, 9)])
    );
}
