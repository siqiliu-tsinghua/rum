use super::*;
use crate::runtime::test_builtins::session_with_test_control_builtins as session;
use crate::runtime::vm::{frames::Frame, machine::probe::with_turn_observer};

#[test]
fn a_positive_level_skips_every_subtree_depth_query() {
    let mut s = session();
    let depth = 64;
    let chain = (0..depth).fold(Expr::small_integer(1), |child, _| {
        Expr::call(system_expr("List"), vec![child])
    });
    // The same no-match traversal with a negative endpoint calibrates
    // the counter at the real VM depth walker, including the atom.
    for (spec, queries) in [("{-1}", depth + 1), ("{1}", 0)] {
        let call = Expr::call(
            system_expr("Replace"),
            vec![
                chain.clone(),
                s.lower_text("0 -> 1").unwrap(),
                s.lower_text(spec).unwrap(),
            ],
        );
        Session::take_vm_replace_depth_queries();
        let result = s.eval_expr_request(call).unwrap();
        assert_eq!(result.termination, None);
        assert_eq!(result.value, chain);
        assert_eq!(Session::take_vm_replace_depth_queries(), queries, "{spec}");
    }
}

#[test]
fn level_zero_mixed_ranges_heads_and_association_values_keep_their_boundaries() {
    let mut s = session();
    for (source, expected) in [
        ("Replace[f[1], 1 -> 2, {0}]", "f[1]"),
        (
            "Replace[f[g[1],h[j[2]],3], _ -> q, {-2,1}]",
            "f[q,h[j[2]],q]",
        ),
        (
            "Replace[f[g[1]], {f -> a,g -> b}, {1,2}, Heads -> True]",
            "a[b[1]]",
        ),
        ("Replace[h[a][1], _ -> q, {-2}, Heads -> True]", "q[1]"),
        ("Replace[h[a][1], _ -> q, {-2}, Heads -> False]", "q"),
        (
            "Replace[System`Association[a -> a,b -> f[a]], a -> z, {1}]",
            "System`Association[a -> z,b -> f[a]]",
        ),
        (
            "Replace[System`Association[g[g[a]] -> 1], _ -> q, {-2}]",
            "q",
        ),
    ] {
        let result = s.eval_request(source).unwrap();
        assert_eq!(result.value, s.lower_text(expected).unwrap(), "{source}");
        assert!(result.messages.is_empty(), "{source}");
    }
}

#[test]
fn below_the_selected_level_a_visit_still_parks_and_rechecks_the_budget() {
    for tight in [false, true] {
        let mut s = session();
        let wait = with_turn_observer(
            Box::new(|m, s| {
                if let Some(Frame::Reconstruct(c)) = m.frames.last() {
                    if matches!(c.work.last(), Some(Work::Rewrite(Task::Visit(_, 2)))) {
                        s.vm_pause_handle().unwrap().request_pause();
                    }
                }
                Ok(())
            }),
            || s.eval_request("Replace[f[g[1],1], 1 -> 2, {1}]"),
        );
        assert_eq!(wait.unwrap_err().error, SessionRequestError::Paused);
        if tight {
            s.set_recursion_limit(0);
        }
        let done = s.resume_paused_vm_request(false).unwrap();
        if tight {
            assert_eq!(
                done.termination,
                Some(EvalTerminationReason::RecursionLimit)
            );
        } else {
            assert_eq!(done.value, s.lower_text("f[g[1],2]").unwrap());
        }
    }
}
