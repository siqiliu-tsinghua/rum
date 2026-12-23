use super::*;
use crate::runtime::{
    EvalError, EvalTerminationReason, RuntimeInputRequest, SessionRequestError,
    debug_tools::resources::{MemoryOwner, occurrence::session_breakdown},
    native_stack_guard::NativeStackEntry,
    test_builtins::session_with_test_control_builtins,
    vm::machine::probe::with_turn_observer,
};
use rum_core::Symbol;
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
struct Roots(Vec<Symbol>, Vec<Expr>);

impl FrameRootVisitor for Roots {
    fn visit_symbol(&mut self, name: &Symbol) {
        self.0.push(*name);
    }
    fn visit_expr(&mut self, expr: &Expr) {
        self.1.push(expr.clone());
    }
}

#[test]
fn settled_selection_proofs_are_charged_visited_and_released_on_slot_reuse() {
    let _native = NativeStackEntry::enter();
    let mut s = session_with_test_control_builtins();
    s.eval_request("f[x_]/;False:=stored").unwrap();
    let mut m = Machine::new(&s, s.lower_text("Null").unwrap()).unwrap();
    let value = s.lower_text("Part[{1},f[idx]]").unwrap();
    let stored = s.lower_text("stored").unwrap();
    m.values.push(value.clone());
    s.current_memory_limit = Some(usize::MAX);
    s.note_accounting_arm();
    m.charge_active(&mut s, 0).unwrap();
    let before = m.payload_bytes();
    record(&mut m.state, &s, 1, 0, &value);
    let mut roots = Roots::default();
    m.state.as_deref().unwrap().settled.trace_roots(&mut roots);
    assert!(roots.0.iter().any(|n| n.name() == "idx"), "{:?}", roots.0);
    assert!(roots.1.contains(&stored), "{:?}", roots.1);
    m.charge_active(&mut s, 0).unwrap();
    let held = m.payload_bytes();
    assert!(held > before);
    let usage = session_breakdown(&s).total().ceiling_bytes();
    let data = marks(&mut m.state).unwrap();
    let old = data[0].path.capacity();
    data[0].path.reserve_exact(37);
    let extra = (data[0].path.capacity() - old) * size_of::<usize>();
    assert!(extra > 0);
    assert_eq!(held + extra, m.payload_bytes());
    let limit = usage + extra - 1;
    s.current_memory_limit = Some(limit);
    assert!(
        matches!(m.charge_active(&mut s,0),Err(EvalError::MemoryConstraintExceeded{limit:n}) if n==limit)
    );
    s.current_memory_limit = Some(limit + 1);
    m.charge_active(&mut s, 0).unwrap();
    s.assert_maintained_memory_accounting();
    discard(&mut m.state, 0);
    assert!(m.release_spent());
    m.charge_active(&mut s, 0).unwrap();
    assert_eq!(m.payload_bytes(), before);
    m.values.clear();
    assert!(!m.settled_root(&mut s, &value));
}

#[test]
fn settled_selection_parked_capacity_survives_two_waits_then_releases() {
    for cancel in [false, true] {
        let mut baseline = [0; 2];
        for reserve in [false, true] {
            let mut s = session_with_test_control_builtins();
            s.resource_limits.eval_memory_limit = Some(usize::MAX);
            let delta = Rc::new(Cell::new(0));
            let observed = delta.clone();
            let mut result = with_turn_observer(
                Box::new(move |m, _| {
                    if reserve && observed.get() == 0 {
                        if let Some(data) = marks(&mut m.state).filter(|data| !data.is_empty()) {
                            let old = data.capacity();
                            data.reserve_exact(101);
                            observed.set((data.capacity() - old) * size_of::<Mark>());
                        }
                    }
                    Ok(())
                }),
                || s.eval_request(r#"{Quiet[Part[{1},3]],InputString["a"],InputString["b"]}"#),
            );
            for (i, prompt) in ["a", "b"].into_iter().enumerate() {
                assert_eq!(
                    result.as_ref().unwrap_err().error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new(prompt)
                    }
                );
                s.assert_maintained_memory_accounting();
                let bytes = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
                if reserve {
                    assert!(delta.get() > 0);
                    assert_eq!(bytes, baseline[i] + delta.get());
                } else {
                    baseline[i] = bytes;
                }
                if i == 0 {
                    result = s.resume_eval_request_with_input("a");
                }
            }
            if cancel {
                s.request_cancel_handle().cancel();
                let done = s
                    .finish_cancelled_pending_evaluation_request()
                    .unwrap()
                    .unwrap();
                assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
            } else {
                let done = s.resume_eval_request_with_input("b").unwrap();
                assert_eq!(
                    done.value.to_string(),
                    r#"List[Part[List[1], 3], "a", "b"]"#
                );
                assert!(done.messages.is_empty());
            }
            assert_eq!(s.engine.active_bytes(), 0);
            for owner in [
                MemoryOwner::PendingSuspension,
                MemoryOwner::ResumingSuspension,
            ] {
                assert_eq!(s.walked_memory_owner_bytes(owner), 0);
            }
            s.assert_maintained_memory_accounting();
            let next = s.eval_request("Part[{1},3]").unwrap();
            assert_eq!(next.messages.len(), 1);
            assert_eq!(next.messages[0].tag, "partw");
        }
    }
}

fn reserve_guard(watches: &mut guards::Watches, decision: bool) -> Option<usize> {
    let guards::Watches::Recording(watches) = watches else {
        return None;
    };
    if decision {
        let facts = &mut watches.last_mut()?.decisions;
        if facts.is_empty() {
            return None;
        }
        let old = facts.capacity();
        facts.reserve_exact(101);
        return Some((facts.capacity() - old) * size_of::<dependencies::Fact>());
    }
    if watches.last()?.reads.is_empty() {
        return None;
    }
    let old = watches.capacity();
    watches.reserve_exact(11);
    let extra = (watches.capacity() - old) * size_of::<guards::Watch>();
    let reads = &mut watches.last_mut()?.reads;
    let old = reads.capacity();
    reads.reserve_exact(101);
    Some(extra + (reads.capacity() - old) * size_of::<Expr>())
}

#[test]
fn settled_selection_parked_guard_reads_have_an_owner() {
    for decision in [false, true] {
        for cancel in [false, true] {
            let mut baseline = 0;
            for reserve in [false, true] {
                let mut s = session_with_test_control_builtins();
                s.resource_limits.eval_memory_limit = Some(usize::MAX);
                s.eval_request(if decision {
                    r#"ready=False;f[x_]/;If[ready,True,(test[x];InputString["guard"];False)]:=1"#
                } else {
                    r#"f[x_]/;(test[x];InputString["guard"];False):=1"#
                })
                .unwrap();
                let delta = Rc::new(Cell::new(0));
                let observed = delta.clone();
                let wait = with_turn_observer(
                    Box::new(move |m, _| {
                        if reserve && observed.get() == 0 {
                            if let Some(extra) = m
                                .state
                                .as_mut()
                                .and_then(|st| st.settled.as_mut())
                                .and_then(|data| reserve_guard(&mut data.1, decision))
                            {
                                observed.set(extra);
                            }
                        }
                        Ok(())
                    }),
                    || s.eval_request("Quiet[Part[{1},f[a]]]"),
                )
                .unwrap_err();
                assert_eq!(
                    wait.error,
                    SessionRequestError::InputRequired {
                        request: RuntimeInputRequest::new("guard")
                    }
                );
                s.assert_maintained_memory_accounting();
                let bytes = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
                if reserve {
                    assert!(delta.get() > 0);
                    assert_eq!(bytes, baseline + delta.get());
                } else {
                    baseline = bytes;
                }
                if cancel {
                    s.request_cancel_handle().cancel();
                    let done = s
                        .finish_cancelled_pending_evaluation_request()
                        .unwrap()
                        .unwrap();
                    assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
                } else {
                    let done = s.resume_eval_request_with_input("a").unwrap();
                    assert_eq!(done.value.to_string(), "Part[List[1], f[a]]");
                    assert!(done.messages.is_empty());
                }
                s.assert_maintained_memory_accounting();
                assert_eq!(s.engine.active_bytes(), 0);
                assert_eq!(
                    s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
                    0
                );
                assert_eq!(
                    s.walked_memory_owner_bytes(MemoryOwner::ResumingSuspension),
                    0
                );
            }
        }
    }
}

#[test]
fn settled_selection_discarded_conditions_do_not_enter_tracking() {
    for (expr, expected) in [
        ("Do[f[i],{i,1,8}]", "Null"),
        ("Part[{Do[f[i],{i,1,8}],5},2]", "5"),
        ("Part[{(f[1];7)},1]", "7"),
    ] {
        let mut s = session_with_test_control_builtins();
        s.eval_request("f[x_]/;allowed[x]:=1").unwrap();
        let done = with_turn_observer(
            Box::new(move |m, _| {
                assert!(
                    m.state
                        .as_ref()
                        .and_then(|st| st.settled.as_ref())
                        .is_none(),
                    "{expr}"
                );
                Ok(())
            }),
            || s.eval_request(expr),
        )
        .unwrap();
        assert_eq!(done.value.to_string(), expected);
    }
}
