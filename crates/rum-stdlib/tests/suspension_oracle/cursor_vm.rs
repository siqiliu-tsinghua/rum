#[test]
fn original_reconstruction_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C4 reconstruction",
        rum_runtime::kernel_api::vm_reconstruct::FAMILY,
        include_str!("inventory/vm-reconstruction-c4.tsv"),
        (27, 116, 152, 803),
    );
}

#[test]
fn original_comparison_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C4 comparison",
        rum_runtime::kernel_api::vm_comparison::FAMILY,
        include_str!("inventory/vm-comparison-c4.tsv"),
        (21, 41, 50, 266),
    );
}

#[test]
fn decorated_orders_can_pause_again_in_the_comparator() {
    use super::descriptors::{Checks, Fixture, Pause, accept};
    use super::vm_family::{cancel_at, forced};
    for (name, data, expected) in [
        ("SortBy", "{2,1,3}", "List[1, 2, 3]"),
        (
            "KeySortBy",
            "<|2->b,1->a,3->c|>",
            "Association[Rule[1, a], Rule[2, b], Rule[3, c]]",
        ),
    ] {
        let mut f = Fixture::new(
            name,
            &format!(
                r#"{name}[{data},
            Function[x,(AppendTo[Global`log,x];If[x==1,InputString["key"]];x)],
            Function[{{x,y}},(Global`calls++; Print[Global`calls];If[Global`calls==2,InputString["order"]];x<y)]]"#
            ),
        );
        f.configure = |session| session.enable_tracing(true);
        f.setup = "Global`calls=0".into();
        f.expected_value = Some(expected.into());
        f.expected_log = Some("List[2, 1, 3]".into());
        f.projections.push("Global`calls".into());
        f.expected_projections.push("3".into());
        for prompt in ["key", "order"] {
            f.pauses.push(Pause {
                kind: rum_runtime::RuntimeInputKind::InputString,
                prompt: prompt.into(),
                answer: "ok".into(),
            });
        }
        f.new_session = Some(super::support::session::walker);
        let mut vm = f.clone();
        vm.new_session = Some(forced);
        for (i, _) in f.pauses.iter().enumerate() {
            assert_eq!(cancel_at(&f, i), cancel_at(&vm, i), "{name} cancel {i}");
        }
        let w = accept(&f, Checks::ALL).unwrap();
        let v = accept(&vm, Checks::ALL).unwrap();
        assert_eq!(
            (w.observation, w.log, w.projections, w.pauses),
            (v.observation, v.log, v.projections, v.pauses),
            "{name}"
        );
    }
}

#[test]
fn enabled_trace_prefixes_match_at_each_family_descriptor() {
    use super::descriptors::{Checks, Variant, accept};
    use rum_runtime::kernel_api::{vm_comparison, vm_reconstruct};
    let mut descriptors = 0;
    for d in super::fixtures::primary::descriptors() {
        let (name, _) = d.entry.split_once('.').unwrap();
        if !vm_reconstruct::FAMILY.contains(&name) && !vm_comparison::FAMILY.contains(&name) {
            continue;
        }
        let mut fixture = (d.factory)(d.entry, Variant::Middle);
        fixture.configure = |s| s.enable_tracing(true);
        // The original run pins an empty trace with tracing off. In this
        // additional run the walker supplies the exact, nonempty prefixes.
        fixture.pause_trace = None;
        fixture.new_session = Some(super::support::session::walker);
        let walker =
            accept(&fixture, Checks::ALL).unwrap_or_else(|e| panic!("walker {}: {e:?}", d.id));
        fixture.pause_trace = Some(walker.pauses.iter().map(|p| p.trace.clone()).collect());
        fixture.new_session = Some(super::vm_family::forced);
        let vm = accept(&fixture, Checks::ALL).unwrap_or_else(|e| panic!("VM {}: {e:?}", d.id));
        assert_eq!(walker.observation, vm.observation, "{}", d.id);
        assert_eq!(walker.pauses, vm.pauses, "{}", d.id);
        assert_eq!(walker.log, vm.log, "{}", d.id);
        assert_eq!(walker.projections, vm.projections, "{}", d.id);
        descriptors += 1;
    }
    assert_eq!(descriptors, 202);
    println!(
        "C4 traced descriptors={descriptors} completion_runs={} PASS",
        descriptors * 4
    );
}

#[test]
fn synchronous_inlets_scan_and_delayed_predicates_resume_and_retire() {
    let rows = super::manifest::rows(include_str!("inventory/vm-catalog-c7.tsv"), 8);
    let mut family = Vec::new();
    let mut phases = String::new();
    for row in rows {
        if row[1] == "SynchronousRust" || matches!(row[0], "Scan" | "DeleteMissing") {
            family.push(row[0]);
            phases.push_str(&format!("{}\t{}\n", row[0], row[3]));
        }
    }
    super::vm_family::compare_family("P7", &family, &phases, (39, 59, 63, 315));
}

#[test]
fn two_wakes_and_stepped_inlets_preserve_trace_and_post_state() {
    use super::descriptors::{Checks, Variant, accept};
    use super::support::{observe::Observation, session};
    use rum_runtime::SessionRequestError;

    let rows = super::manifest::rows(include_str!("inventory/vm-catalog-c7.tsv"), 8);
    let mut total = 0;
    for d in super::fixtures::primary::descriptors() {
        let (head, _) = d.entry.split_once('.').unwrap();
        if !rows.iter().any(|r| {
            r[0] == head
                && (r[1] == "SynchronousRust"
                    || matches!(
                        head,
                        "Scan"
                            | "DeleteMissing"
                            | "For"
                            | "While"
                            | "Until"
                            | "Do"
                            | "Table"
                            | "Sum"
                            | "Product"
                            | "Fold"
                            | "Block"
                            | "Module"
                            | "CatchExceptions"
                            | "InputString"
                            | "Input"
                            | "MatchQ"
                            | "Replace"
                            | "ReplaceAll"
                            | "ReplaceAllUnheld"
                            | "ReplaceAt"
                            | "ReplaceList"
                            | "ReplaceRepeated"
                            | "ReplacePart"
                            | "WithCleanup"
                    ))
        }) {
            continue;
        }
        let mut f = (d.factory)(d.entry, Variant::Twice);
        f.configure = |s| s.enable_tracing(true);
        f.pause_trace = None;
        f.new_session = Some(session::walker);
        let walker = accept(&f, Checks::ALL).unwrap_or_else(|e| panic!("walker {}: {e:?}", d.id));
        assert_eq!(walker.pauses.len(), f.pauses.len(), "{}", d.id);
        assert!(walker.pauses.len() >= 2, "{}", d.id);
        assert!(!walker.observation.trace.is_empty(), "{}", d.id);
        f.pause_trace = Some(walker.pauses.iter().map(|p| p.trace.clone()).collect());
        f.new_session = Some(session::forced);
        let vm = accept(&f, Checks::ALL).unwrap_or_else(|e| panic!("VM {}: {e:?}", d.id));
        assert_eq!(walker.observation, vm.observation, "{}", d.id);
        assert_eq!(walker.pauses, vm.pauses, "{}", d.id);
        assert_eq!(walker.log, vm.log, "{}", d.id);
        assert_eq!(walker.projections, vm.projections, "{}", d.id);

        for stop in 0..f.pauses.len() {
            f.new_session = Some(session::walker);
            let reference = super::vm_family::cancel_at(&f, stop);
            f.new_session = Some(session::forced);
            assert_eq!(
                super::vm_family::cancel_at(&f, stop),
                reference,
                "{} at {stop}",
                d.id
            );
        }

        let mut s = f.session();
        for pause in &f.pauses {
            s.queue_input_response(&pause.answer);
        }
        s.vm_pause_handle().unwrap().request_pause();
        let mut result = s.eval_request(&f.source);
        let mut steps = 0;
        while matches!(&result, Err(failure) if failure.error == SessionRequestError::Paused) {
            steps += 1;
            assert!(steps < 10000, "{}", d.id);
            result = s.resume_paused_vm_request(true);
        }
        assert!(steps > 1, "{}", d.id);
        assert_eq!(
            Observation::from_output(&result),
            walker.observation,
            "{}",
            d.id
        );
        session::empty_queue(&mut s).unwrap();
        assert_eq!(
            s.eval_request("Global`log").unwrap().value,
            walker.log,
            "{}",
            d.id
        );
        for (src, expected) in f.projections.iter().zip(walker.projections) {
            assert_eq!(s.eval_request(src).unwrap().value, expected, "{}", d.id);
        }
        session::fresh(&mut s).unwrap();
        total += 1;
    }
    assert_eq!(total, 139);
    println!("P7 traced repeated wake, cancellation and single-step descriptors={total} PASS");
}
