use super::descriptors::{Checks, Fixture, Variant, accept};
use super::fixtures::primary::descriptors;
use super::support::{observe::Observation, session};
use rum_runtime::{EvalTerminationReason, SessionRequestError};
use std::collections::BTreeSet;

pub(super) fn cancel_at(
    f: &Fixture,
    index: usize,
) -> (Vec<Observation>, Observation, Vec<rum_core::Expr>) {
    assert!(index < f.pauses.len(), "missing pause {index} for {}", f.id);
    let mut s = f.session();
    let mut output = super::support::drive::start(&mut s, &f.source, f.breakpoint);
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
    let state: Vec<_> = std::iter::once("Global`log")
        .chain(f.projections.iter().map(String::as_str))
        .map(|src| s.eval_request(src).unwrap().value)
        .collect();
    let done = Observation::from_output(&Ok(cancelled));
    super::frozen::cancel(f, index, &pauses, &done, &state);
    (pauses, done, state)
}

pub(super) fn compare_family(
    stage: &str,
    family: &[&str],
    inventory: &str,
    expected: (usize, usize, usize, usize),
) {
    let registry = descriptors();
    let mut phase_count = BTreeSet::new();
    let ledger: Vec<_> = inventory
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('\t').unwrap())
        .collect();
    assert_eq!(ledger.iter().map(|r| r.0).collect::<Vec<_>>(), family);
    let expected_phases: BTreeSet<_> = ledger.iter().flat_map(|r| r.1.split(',')).collect();
    let mut descriptors = 0;
    let mut variants = 0;
    let mut abandonments = 0;
    for &name in family {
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
                f.breakpoint = false;
                let direct = accept(&f, Checks::ALL)
                    .unwrap_or_else(|e| panic!("direct {} {variant:?}: {e:?}", d.id));
                f.breakpoint = true;
                let vm = accept(&f, Checks::ALL)
                    .unwrap_or_else(|e| panic!("VM {} {variant:?}: {e:?}", d.id));
                assert_eq!(
                    (
                        &direct.observation,
                        &direct.log,
                        &direct.projections,
                        &direct.pauses
                    ),
                    (&vm.observation, &vm.log, &vm.projections, &vm.pauses),
                    "{} {variant:?}",
                    d.id
                );
                row_variants += 1;
            }
            let twice = (d.factory)(d.entry, Variant::Twice);
            if d.boundary {
                assert!(twice.pauses.is_empty(), "retired child escaped {}", d.id);
                continue;
            }
            for index in [0, 1] {
                let mut f = twice.clone();
                f.breakpoint = false;
                abandonments += 2;
                let direct = cancel_at(&f, index);
                f.breakpoint = true;
                assert_eq!(direct, cancel_at(&f, index), "abandon {} at {index}", d.id);
            }
        }
        assert!(row_variants > 0, "missing {name} descriptor");
        variants += row_variants;
        println!("{stage} {name} variants={row_variants} direct/breakpoint queued/paused PASS");
    }
    assert_eq!(phase_count, expected_phases);
    assert_eq!(
        (family.len(), phase_count.len(), descriptors, variants),
        expected
    );
    println!(
        "{stage} rows={} phases={} descriptors={descriptors} variants={variants} completion_runs={} abandonment_runs={} PASS",
        family.len(),
        phase_count.len(),
        variants * 4,
        abandonments
    );
}
