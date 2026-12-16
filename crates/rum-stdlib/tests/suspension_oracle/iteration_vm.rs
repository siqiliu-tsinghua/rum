#[test]
fn original_loop_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C5 loop",
        rum_runtime::kernel_api::vm_loops::FAMILY,
        include_str!("inventory/vm-loop-c5.tsv"),
        (7, 16, 16, 80),
    );
}

#[test]
fn original_lazy_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C5 lazy",
        rum_runtime::kernel_api::vm_lazy::FAMILY,
        include_str!("inventory/vm-lazy-c5.tsv"),
        (10, 14, 16, 81),
    );
}

#[test]
fn traced_loop_and_lazy_prefixes_match_at_each_descriptor() {
    use super::descriptors::{Checks, Variant, accept};
    use rum_runtime::kernel_api::{vm_lazy, vm_loops};
    let mut count = 0;
    for d in super::fixtures::primary::descriptors() {
        let (name, _) = d.entry.split_once('.').unwrap();
        if !vm_loops::FAMILY.contains(&name) && !vm_lazy::FAMILY.contains(&name) {
            continue;
        }
        let mut fixture = (d.factory)(d.entry, Variant::Middle);
        fixture.trace_replay = true;
        fixture.configure = |_| {};
        fixture.pause_trace = None;
        fixture.breakpoint = false;
        let direct =
            accept(&fixture, Checks::ALL).unwrap_or_else(|e| panic!("direct {}: {e:?}", d.id));
        fixture.breakpoint = true;
        let vm = accept(&fixture, Checks::ALL).unwrap_or_else(|e| panic!("VM {}: {e:?}", d.id));
        for (w, v) in direct
            .pauses
            .iter()
            .chain([&direct.observation])
            .zip(vm.pauses.iter().chain([&vm.observation]))
        {
            // Report the first differing trace event, including an early end.
            for i in 0..w.trace.len().max(v.trace.len()) {
                assert_eq!(w.trace.get(i), v.trace.get(i), "{} trace event {i}", d.id);
            }
            assert_eq!(w, v, "{}", d.id);
        }
        assert_eq!(direct.log, vm.log, "{}", d.id);
        assert_eq!(direct.projections, vm.projections, "{}", d.id);
        count += 1;
    }
    assert_eq!(count, 32);
    println!(
        "C5 traced descriptors={count} completion_runs={} PASS",
        count * 4
    );
}
