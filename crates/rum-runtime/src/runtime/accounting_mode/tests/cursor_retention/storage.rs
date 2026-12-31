use super::*;

#[cfg(target_pointer_width = "64")]
#[test]
fn stock_route_and_prefix_slots_stay_in_their_original_size_classes() {
    // The empty cursor store is part of the route even on canonical VM calls.
    // Crossing 1 KiB perturbs the allocator on unrelated workloads.
    assert!(
        size_of::<AccountingRoute>() <= 1024,
        "route = {}",
        size_of::<AccountingRoute>()
    );
    assert_eq!(size_of::<ActivePrefix>(), 32);
}

#[test]
fn cold_cursor_admission_includes_slot_and_ledger_once() {
    let mut s = armed();
    let state = Arc::new(probe_state(777));
    let payload =
        crate::runtime::debug_tools::resources::vm_payload_bytes(|v| state.trace_roots(v));
    let base = s.checkpoint_memory_proxy_bytes().unwrap();
    let infrastructure =
        size_of::<CursorSlot>() + size_of::<RetentionLedger>() + 2 * size_of::<usize>();
    let fits = base + infrastructure + payload;
    assert!(s.retention_snapshot().is_none());
    s.current_memory_limit = Some(fits - 1);
    let refused = s.with_retained_cursor(state.clone(), |_, _, _| -> Result<(), EvalError> {
        panic!("a cold slot must also fit")
    });
    assert!(
        matches!(refused, Err(EvalError::MemoryConstraintExceeded { limit }) if limit == fits - 1)
    );
    assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(base));
    assert!(s.retention_snapshot().is_none());
    assert_eq!(s.retained_cursor_live_entries(), (0, 0));
    s.current_memory_limit = Some(fits);
    for _ in 0..2 {
        s.with_retained_cursor(state.clone(), |s, _, _| {
            assert_eq!(
                s.checkpoint_memory_proxy_bytes(),
                Some(base + infrastructure)
            );
            assert_eq!(s.retained_admission_bytes(), Some(payload));
            s.enforce_active_memory_limit_for_projected_bytes(0)
        })
        .unwrap();
        assert_eq!(observe(&s).live, 0);
    }
}

#[test]
fn request_budget_reset_charges_live_payload_once_across_both_flips() {
    let mut s = unarmed();
    let state = Arc::new(probe_state(321));
    let payload =
        crate::runtime::debug_tools::resources::vm_payload_bytes(|v| state.trace_roots(v));
    s.with_retained_cursor(state, |s, _, _| {
        assert_eq!(s.retained_cursor_walk_admission_bytes(), payload);
        assert!(s.retention_snapshot().is_none());
        s.resource_limits.eval_memory_limit = Some(1_000_000_000);
        s.begin_top_level_interrupt_budget();
        let exact = s.checkpoint_memory_proxy_bytes().unwrap() + payload;
        for limit in [None, Some(exact - 1), Some(exact), None, Some(exact)] {
            s.resource_limits.eval_memory_limit = limit;
            s.begin_top_level_interrupt_budget();
            assert_eq!(s.current_memory_limit, limit);
            assert_eq!(s.retained_cursor_walk_admission_bytes(), 0);
            assert_eq!(s.retained_admission_bytes(), Some(payload));
            assert_eq!(observe(s).bytes, Some(payload));
            assert_eq!(observe(s).live, 1);
            assert_eq!(s.retained_cursor_discipline(), Ok(()));
            let result = s.enforce_active_memory_limit_for_projected_bytes(0);
            if limit == Some(exact - 1) {
                assert!(matches!(result, Err(EvalError::MemoryConstraintExceeded { limit }) if limit == exact - 1));
            } else {
                result?;
            }
        }
        Ok::<_, EvalError>(())
    }).unwrap();
    assert_eq!(observe(&s).live, 0);
    assert_eq!(observe(&s).releases, 1);
}

#[test]
fn an_exhausted_epoch_cannot_revalidate_the_first_turn() {
    let mut s = armed();
    let state = Arc::new(probe_state(20));
    let first = s
        .with_retained_cursor(state.clone(), |_, turn, _| {
            Ok::<_, EvalError>(turn.replay_for_test())
        })
        .unwrap();
    s.accounting_route.as_mut().unwrap().cursors[0].epoch = u32::MAX;
    // A wrapping generation would issue epoch zero and then epoch one,
    // making the turn from the first call usable during the third.
    for _ in 0..2 {
        s.with_retained_cursor(state.clone(), |s, _, _| {
            assert!(s.take_fold_list_result(&first, &mut blank_fold()).is_err());
            assert_eq!(s.retained_cursor_live_entries(), (1, 0));
            Ok::<_, EvalError>(())
        })
        .unwrap();
    }
    assert_eq!(s.accounting_route.as_ref().unwrap().cursors.len(), 2);
    assert_eq!(observe(&s).live, 0);
}
