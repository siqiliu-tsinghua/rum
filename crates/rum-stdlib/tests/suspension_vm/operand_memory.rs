//! A proof taken before a memory limit is armed can still affect that limit.
use super::*;

fn check_boundary(
    widths: &[usize],
    hit: bool,
    label: &str,
    run: fn(&mut Session, &str, &str, bool) -> SessionEvalResponse,
) {
    for &width in widths {
        let args = (1..=width)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let subject = if hit {
            args.clone()
        } else {
            args.replacen('1', "0", 1)
        };
        let source = format!("MatchQ[gMicroWideMatcher[{subject}],gMicroWideMatcher[{args}]]");
        let passes = |limit, debugger: bool| {
            let mut s = Session::new_suspension_vm();
            rum_stdlib::install_core(&mut s);
            let _handle = debugger.then(|| s.vm_pause_handle().unwrap());
            let budget = format!("MemoryConstrained[123,{limit},456]");
            let result = run(&mut s, &source, &budget, hit);
            assert!(result.termination.is_none() && result.messages.is_empty());
            if result.value == int(123) {
                true
            } else {
                assert_eq!(result.value, int(456));
                false
            }
        };

        // Fresh sessions keep earlier trials from warming either arm's caches.
        let boundary = |ordinary| {
            let (mut low, mut high) = (0usize, 1usize << 20);
            assert!(!passes(low, ordinary));
            while !passes(high, ordinary) {
                high = high.checked_mul(2).unwrap();
            }
            while high - low > 1 {
                let trial = low + (high - low) / 2;
                if passes(trial, ordinary) {
                    high = trial;
                } else {
                    low = trial;
                }
            }
            assert!(!passes(low, ordinary) && passes(high, ordinary) && passes(high + 1, ordinary));
            high
        };
        let ordinary = boundary(true);
        let private = boundary(false);
        println!(
            "exact first passing byte {label} width={width} hit={hit} ordinary={ordinary} private={private}"
        );
        assert_eq!(private, ordinary, "{label} width {width}, hit {hit}");
    }
}

fn next_request(s: &mut Session, source: &str, budget: &str, hit: bool) -> SessionEvalResponse {
    assert_eq!(
        s.eval_request(source).unwrap().value,
        Expr::system_symbol(if hit { "True" } else { "False" })
    );
    s.eval_request(budget).unwrap()
}

fn after_input(s: &mut Session, source: &str, budget: &str, _: bool) -> SessionEvalResponse {
    let pending = s
        .eval_request(&format!(
            r#"{source}; InputString["after match"]; {budget}"#
        ))
        .unwrap_err();
    assert_eq!(
        pending.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("after match"),
        }
    );
    s.resume_eval_request_with_input("continue").unwrap()
}

#[test]
fn unmetered_match_preserves_memory_threshold_on_the_next_request() {
    check_boundary(&[4, 800, 1600], true, "next", next_request);
}

#[test]
fn unmetered_match_preserves_memory_threshold_after_parent_resume() {
    check_boundary(&[4, 800, 1600], true, "resumed", after_input);
}

#[test]
fn same_arity_miss_preserves_the_next_and_resumed_memory_thresholds() {
    check_boundary(&[4, 800], false, "next", next_request);
    check_boundary(&[4, 800], false, "resumed", after_input);
}
