//! Costs of an unmetered rule-list read can survive its return and a host wait.
use super::*;

const RULES: &str = "r={a->1,b->2,c->3}";
const STORES: &str = "Do[x=r,{4}]";

fn check_budget(
    label: &str,
    definition: &str,
    run: impl Fn(&mut Session, &str) -> SessionEvalResponse,
) {
    let passes = |budget: usize, ordinary: bool| {
        let mut s = Session::new_suspension_vm();
        rum_stdlib::install_core(&mut s);
        let _debugger = ordinary.then(|| s.vm_pause_handle().unwrap());
        s.eval_request(definition).unwrap();
        let result = run(&mut s, &format!("MemoryConstrained[123,{budget},456]"));
        assert!(result.messages.is_empty() && result.termination.is_none());
        if result.value == int(123) {
            true
        } else {
            assert_eq!(result.value, int(456));
            false
        }
    };

    let boundary = |ordinary| {
        let (mut low, mut high) = (0, 1 << 20);
        assert!(!passes(low, ordinary));
        while !passes(high, ordinary) {
            high = high.checked_mul(2).unwrap();
        }
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if passes(mid, ordinary) {
                high = mid;
            } else {
                low = mid;
            }
        }
        assert!(!passes(high - 1, ordinary));
        assert!(passes(high, ordinary) && passes(high + 1, ordinary));
        high
    };
    let ordinary = boundary(true);
    let private = boundary(false);
    println!("rule-list first passing byte {label} ordinary={ordinary} private={private}");
    assert_eq!(
        private, ordinary,
        "{label} changed the caller's memory threshold"
    );
}

fn after_input(s: &mut Session, read: &str, budget: &str) -> SessionEvalResponse {
    let err = s
        .eval_request(&format!(r#"{read}; InputString["after rules"]; {budget}"#))
        .unwrap_err();
    assert_eq!(
        err.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("after rules"),
        }
    );
    s.resume_eval_request_with_input("continue").unwrap()
}

#[test]
fn literal_list_control_preserves_next_and_resumed_thresholds() {
    let body = "Do[{1,2,3,4},{i,1,8}]";
    check_budget("literal list next", "i=99", |s, budget| {
        s.eval_request(body).unwrap();
        assert_eq!(s.eval_request("i").unwrap().value, int(99));
        s.eval_request(budget).unwrap()
    });
    check_budget("literal list resumed", "i=99", |s, budget| {
        after_input(s, body, budget)
    });
}

#[test]
fn repeated_immediate_rule_reads_preserve_the_next_requests_memory_threshold() {
    check_budget("four stores, next request", RULES, |s, budget| {
        assert_eq!(
            s.eval_request(STORES).unwrap().value,
            Expr::system_symbol("Null")
        );
        s.eval_request(budget).unwrap()
    });
}

#[test]
fn repeated_immediate_rule_reads_preserve_the_resumed_parents_memory_threshold() {
    check_budget("four stores, resumed parent", RULES, |s, budget| {
        after_input(s, STORES, budget)
    });
}

#[test]
fn a_discarded_sixteen_rule_read_preserves_the_resumed_parents_memory_threshold() {
    let rules = (1..=16)
        .map(|k| format!("key{k}->{k}"))
        .collect::<Vec<_>>()
        .join(",");
    check_budget(
        "discarded wide read, resumed parent",
        &format!("r={{{rules}}}"),
        |s, budget| after_input(s, "r", budget),
    );
}
