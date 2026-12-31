//! Check ownership inside the drive scope. A late lease release would
//! be invisible once the scope returns.
use super::*;
use crate::runtime::debug_tools::resources::{retained_expr_bytes, vm_payload_bytes};

#[test]
fn freeze_releases_the_owner_before_park_and_only_on_success() {
    for (armed, short) in [(false, false), (true, true), (true, false)] {
        let mut session = if armed { super::armed() } else { unarmed() };
        let state = Arc::new(probe_state(512));
        let payload = vm_payload_bytes(|v| state.trace_roots(v));
        session
            .with_retained_cursor(state, |s, turn, state| {
                assert_eq!(s.retained_admission_bytes(), Some(payload));
                if armed {
                    s.current_memory_limit =
                        Some(admission(s) + probe_shell() - usize::from(short));
                }
                let frozen = s.freeze_retained_cursor::<_, ProbeFrame>(turn, &state);
                if short {
                    assert!(
                        matches!(frozen, Err(EvalError::MemoryConstraintExceeded { limit })
                        if Some(limit) == s.current_memory_limit)
                    );
                    assert_eq!(s.retained_cursor_live_entries(), (1, 0));
                    assert_eq!(observe(s).bytes, Some(payload));
                    assert_eq!(observe(s).live, 1);
                } else {
                    frozen.unwrap();
                    assert_eq!(s.retained_cursor_live_entries(), (0, 0), "before park");
                    assert_eq!(s.retained_admission_bytes(), Some(0));
                    assert_eq!(s.retained_cursor_walk_admission_bytes(), 0);
                    if armed {
                        assert_eq!(observe(s).live, 0);
                        assert_eq!(observe(s).bytes, Some(0));
                        assert_eq!(observe(s).releases, 1);
                    }
                    assert!(s.take_fold_list_result(turn, &mut blank_fold()).is_err());
                }
                assert_eq!(s.retained_cursor_discipline(), Ok(()));
                Ok::<(), EvalError>(())
            })
            .unwrap();
        assert_eq!(session.retained_cursor_live_entries(), (0, 0));
        if armed {
            assert_eq!(observe(&session).releases, 1, "exactly one release");
        }
    }
}

struct OwnedFold(Fold);

impl FrameRootTrace for OwnedFold {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        self.0.trace_roots(v);
        v.visit_vm_capacity(self.0.history.capacity(), size_of::<Expr>());
    }
}

fn assert_held(s: &Session, state: &OwnedFold) {
    let actual = vm_payload_bytes(|v| state.trace_roots(v));
    assert_eq!(s.retained_admission_bytes(), Some(actual));
    assert_eq!(observe(s).bytes, Some(actual));
    assert_eq!(s.retained_cursor_discipline(), Ok(()));
}

fn spare_answer() -> Expr {
    let mut value = String::with_capacity(4096);
    value.push('x');
    Expr::string(value)
}

#[test]
fn exact_entry_adoption_and_publication_match_the_original_walks() {
    let mut s = armed();
    let mut fold = blank_fold();
    fold.current = Some(Expr::small_integer(7));
    fold.history = vec![Expr::small_integer(7)];
    let state = Arc::new(OwnedFold(fold));
    let payload = vm_payload_bytes(|v| state.trace_roots(v));
    // Hold infrastructure fixed when measuring just the payload admission.
    s.with_retained_cursor(Arc::new(probe_state(1)), |_, _, _| Ok::<_, EvalError>(()))
        .unwrap();
    let entry_limit = admission(&s) + payload;
    s.current_memory_limit = Some(entry_limit - 1);
    let refused = s.with_retained_cursor(state.clone(), |_, _, _| -> Result<(), EvalError> {
        panic!("entry refused before the first effect")
    });
    assert!(
        matches!(refused, Err(EvalError::MemoryConstraintExceeded { limit }) if limit == entry_limit - 1)
    );
    assert_eq!(observe(&s).live, 0);
    s.current_memory_limit = Some(entry_limit);
    s.with_retained_cursor(state, |s, turn, mut state| {
        assert_eq!(admission(s), entry_limit);
        assert_held(s, &state);
        let state = Arc::get_mut(&mut state).unwrap();
        for growth in [3, 0] {
            let answer = spare_answer();
            let moved = vm_payload_bytes(|v| answer.trace_roots(v));
            let cloned = retained_expr_bytes(&answer.clone());
            assert_eq!(moved - cloned, 4095);
            let peak = admission(s) + 2 * moved + growth * size_of::<Expr>();
            let old_len = state.0.history.len();
            let old_capacity = state.0.history.capacity();
            let old_current = state.0.current.clone();
            let ledger = observe(s);
            s.current_memory_limit = Some(peak - 1);
            let refused = s.adopt_fold_list_step(turn, &mut state.0, spare_answer());
            assert!(matches!(refused, Err(EvalError::MemoryConstraintExceeded { limit }) if limit == peak - 1));
            assert_eq!(state.0.history.len(), old_len);
            assert_eq!(state.0.history.capacity(), old_capacity);
            assert_eq!(state.0.current, old_current);
            assert_eq!(observe(s), ledger);
            s.current_memory_limit = Some(peak);
            s.adopt_fold_list_step(turn, &mut state.0, answer)?;
            assert_eq!(state.0.history.capacity(), old_capacity + growth);
            assert_held(s, state);
        }
        let moved = vm_payload_bytes(|v| {
            state.0.history.trace_roots(v);
            v.visit_vm_capacity(state.0.history.capacity(), size_of::<Expr>());
        });
        let prior = admission(s);
        let result = s.take_fold_list_result(turn, &mut state.0)?;
        assert_eq!(state.0.history.capacity(), 0);
        assert_held(s, state);
        assert_eq!(admission(s), prior - moved);
        let publish = prior - moved + vm_payload_bytes(|v| result.trace_roots(v));
        s.current_memory_limit = Some(publish - 1);
        assert!(matches!(s.enforce_active_resource_limits_for_expr(&result),
            Err(EvalError::MemoryConstraintExceeded { limit }) if limit == publish - 1));
        s.current_memory_limit = Some(publish);
        s.enforce_active_resource_limits_for_expr(&result)
    }).unwrap();
    assert_eq!(observe(&s).live, 0);
}
