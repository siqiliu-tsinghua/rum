//! A proof taken before a memory limit is armed can still affect that limit.
use super::*;

fn check_boundary(run: impl Fn(&mut Session, &str, &str) -> SessionEvalResponse) {
    for width in [4, 800, 1600] {
        let args = (1..=width)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let operand = format!("gMicroWideMatcher[{args}]");
        let source = format!("MatchQ[{operand},{operand}]");
        let passes = |limit, debugger: bool| {
            let mut s = Session::new_suspension_vm();
            rum_stdlib::install_core(&mut s);
            // Exporting a debugger selects the ordinary instruction boundaries.
            let _handle = debugger.then(|| s.vm_pause_handle().unwrap());
            let budget = format!("MemoryConstrained[123,{limit},456]");
            let result = run(&mut s, &source, &budget);
            assert!(result.termination.is_none() && result.messages.is_empty());
            if result.value == int(123) {
                true
            } else {
                assert_eq!(result.value, int(456));
                false
            }
        };

        // Each trial owns a fresh session. Earlier thresholds must not warm
        // the measured session's caches or change the capacity of its stacks.
        let (mut low, mut high) = (0usize, 1usize << 20);
        assert!(!passes(low, true));
        while !passes(high, true) {
            high = high.checked_mul(2).unwrap();
        }
        while high - low > 1 {
            let trial = low + (high - low) / 2;
            if passes(trial, true) {
                high = trial;
            } else {
                low = trial;
            }
        }
        for (limit, expected) in [(low, false), (high, true), (high + 1, true)] {
            assert_eq!(
                passes(limit, false),
                expected,
                "width {width}, budget {limit}, ordinary first passing byte {high}"
            );
        }
    }
}

#[test]
fn unmetered_match_preserves_memory_threshold_on_the_next_request() {
    check_boundary(|s, source, budget| {
        assert_eq!(
            s.eval_request(source).unwrap().value,
            Expr::system_symbol("True")
        );
        s.eval_request(budget).unwrap()
    });
}

#[test]
fn unmetered_match_preserves_memory_threshold_after_parent_resume() {
    check_boundary(|s, source, budget| {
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
    });
}
