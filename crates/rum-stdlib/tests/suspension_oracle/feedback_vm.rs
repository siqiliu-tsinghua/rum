use super::descriptors::{Checks, Fixture, Variant, accept};
use super::fixtures::primary::descriptors;
use super::support::{observe::Observation, session};
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};
use std::collections::BTreeSet;

fn forced() -> Session {
    let s = Session::new_suspension_vm();
    assert!(s.vm_pause_handle().is_some());
    session::initialize(s)
}

fn cancel_at(f: &Fixture, index: usize) -> (Vec<Observation>, Observation, Vec<rum_core::Expr>) {
    let mut s = f.session();
    let mut output = s.eval_request(&f.source);
    let mut pauses = Vec::new();
    for (i, p) in f.pauses.iter().enumerate().take(index + 1) {
        let request = s.pending_input_request().unwrap();
        assert_eq!((&request.prompt, request.kind), (&p.prompt, p.kind));
        assert!(
            matches!(&output,Err(f) if f.error == SessionRequestError::InputRequired{request:request.clone()})
        );
        pauses.push(Observation::from_output(&output));
        if i < index {
            output = s.resume_eval_request_with_input(&p.answer);
        }
    }
    s.request_cancel_handle().cancel();
    let cancelled = s
        .finish_cancelled_pending_evaluation_request()
        .unwrap()
        .unwrap();
    assert_eq!(
        cancelled.termination,
        Some(EvalTerminationReason::Cancelled)
    );
    assert!(s.pending_input_request().is_none());
    assert!(s.resume_eval_request_with_input("unowned").is_err());
    session::empty_queue(&mut s).unwrap();
    let state = std::iter::once("Global`log")
        .chain(f.projections.iter().map(String::as_str))
        .map(|src| s.eval_request(src).unwrap().value)
        .collect();
    (pauses, Observation::from_output(&Ok(cancelled)), state)
}

#[test]
fn original_feedback_descriptors_agree_across_engines() {
    let registry = descriptors();
    let mut phase_count = BTreeSet::new();
    let ledger: Vec<_> = include_str!("inventory/vm-feedback-c1.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('\t').unwrap())
        .collect();
    assert_eq!(
        ledger.iter().map(|r| r.0).collect::<Vec<_>>(),
        rum_runtime::kernel_api::vm_feedback::FAMILY
    );
    let expected_phases: BTreeSet<_> = ledger.iter().flat_map(|r| r.1.split(',')).collect();
    let mut descriptors = 0;
    let mut variants = 0;
    for &name in rum_runtime::kernel_api::vm_feedback::FAMILY {
        let mut row_variants = 0;
        for d in registry.iter().filter(|d| {
            d.entry
                .split_once('.')
                .is_some_and(|(head, _)| head == name)
        }) {
            descriptors += 1;
            phase_count.insert(d.entry);
            for &variant in d.variants {
                let mut f = (d.factory)(d.entry, variant);
                let walker = accept(&f, Checks::ALL)
                    .unwrap_or_else(|e| panic!("walker {} {variant:?}: {e:?}", d.id));
                f.new_session = forced;
                let vm = accept(&f, Checks::ALL)
                    .unwrap_or_else(|e| panic!("VM {} {variant:?}: {e:?}", d.id));
                assert_eq!(
                    (
                        &walker.observation,
                        &walker.log,
                        &walker.projections,
                        &walker.pauses
                    ),
                    (&vm.observation, &vm.log, &vm.projections, &vm.pauses),
                    "{} {variant:?}",
                    d.id
                );
                row_variants += 1;
            }
            for index in [0, 1] {
                let mut f = (d.factory)(d.entry, Variant::Twice);
                let walker = cancel_at(&f, index);
                f.new_session = forced;
                assert_eq!(walker, cancel_at(&f, index), "abandon {} at {index}", d.id);
            }
        }
        assert!(row_variants > 0, "missing {name} descriptor");
        variants += row_variants;
        println!("C1 {name} variants={row_variants} walker/VM queued/paused PASS");
    }
    assert_eq!(phase_count, expected_phases);
    assert_eq!(
        (
            rum_runtime::kernel_api::vm_feedback::FAMILY.len(),
            phase_count.len(),
            descriptors,
            variants
        ),
        (25, 29, 36, 193)
    );
    println!(
        "C1 rows=25 phases=29 descriptors=36 variants=193 completion_runs=772 abandonment_runs=144 PASS"
    );
}
