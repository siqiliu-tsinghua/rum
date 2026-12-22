//! Do not trust the lifecycle function's return count alone. Observe exactly
//! which stop, prompt, answer and termination path passed all E1 checks.
use crate::oracle::{
    descriptors::{Fixture, Pause, Variant, exercise_buffered},
    fixtures::primary::{self, Descriptor},
    support::lifecycle::{Event, capture},
};
use rum_runtime::RuntimeInputRequest;

fn event(buffered: bool, stop: usize, reset: bool, p: &Pause) -> Event {
    let request = RuntimeInputRequest {
        kind: p.kind,
        prompt: p.prompt.clone(),
        password: false,
    };
    Event {
        buffered,
        stop,
        reset,
        plan: (request, p.answer.clone()),
    }
}

fn watch(id: &str, f: &Fixture, modes: &[bool], run: impl FnOnce() -> usize) -> Result<(), String> {
    let mut want = Vec::new();
    for &buffered in modes {
        for stop in f.lifecycle_pauses {
            for reset in [false, true] {
                want.push(event(buffered, stop, reset, &f.pauses[stop]));
            }
        }
    }
    let (count, actual) = capture(run);
    if count != 6 * modes.len() || actual != want {
        return Err(format!(
            "lifecycle {id} count={count} got {actual:?} expected {want:?}"
        ));
    }
    Ok(())
}

pub(super) fn verify(d: &Descriptor, f: &Fixture) -> Result<(), String> {
    let modes: &[bool] = if d.entry == "Evaluator.defaultFallback" {
        &[true, false]
    } else {
        &[false]
    };
    watch(d.id, f, modes, || (d.lifecycle)(f))
}

pub(super) fn buffered(d: &Descriptor, f: &Fixture) {
    watch(d.id, f, &[true], || {
        exercise_buffered(f, |s, _, _| {
            assert_eq!(
                s.eval_request("ValueQ[Global`oracleOverlap]")
                    .unwrap()
                    .value
                    .to_string(),
                "False"
            );
        })
    })
    .unwrap()
}

#[test]
fn shared_lifecycles_and_counterfeit_count() {
    let mut shared = 0;
    let mut rejected = 0;
    for mut d in primary::descriptors() {
        if matches!(
            d.entry,
            "Evaluator.callPreparation"
                | "Evaluator.defaultFallback"
                | "Input.request"
                | "Input.parsedAnswer"
                | "InputString.request"
        ) {
            verify(&d, &(d.factory)(d.entry, Variant::Twice)).unwrap();
            shared += 1;
        }
        if d.id == "Fold.callback" {
            let f = (d.factory)(d.entry, Variant::Twice);
            verify(&d, &f).unwrap();
            let real = d.lifecycle;
            d.lifecycle = |_| 6;
            let red = verify(&d, &f).unwrap_err();
            assert!(red.starts_with("lifecycle Fold.callback count=6 got []"));
            println!("E2 rejected {red}");
            rejected += 1;
            d.lifecycle = real;
            verify(&d, &f).unwrap();
        }
    }
    assert_eq!((shared, rejected), (7, 1));
    println!("E2 shared lifecycle 7/60 PASS");
}
