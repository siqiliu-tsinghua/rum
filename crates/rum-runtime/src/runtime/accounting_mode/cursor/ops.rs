//! The sealed driver surface: the scope, the step ops and the owner
//! transfers. Every byte count is weighed here from the state's own
//! root trace, never supplied by a caller.
use super::*;

impl Session {
    // --- driver surface --------------------------------------------------

    /// Drive a saved native fold under an admission owner. The scope owns the
    /// state: it weighs it, admits it, hands the driver's own `Arc` to the
    /// body, and removes the entry on every exit. A freeze inside the body
    /// consumes the entry itself; the guard then has nothing to remove.
    #[doc(hidden)]
    pub fn with_retained_cursor<R, T, E>(
        &mut self,
        state: Arc<R>,
        body: impl FnOnce(&mut Session, &RetainedCursorTurn, Arc<R>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        R: FrameRootTrace + Send + Sync + 'static,
        E: From<EvalError>,
    {
        let turn = match self.begin_retained_cursor(state.as_ref(), CursorOrigin::Drive) {
            Ok(turn) => turn,
            Err(error) => return Err(E::from(error)),
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| body(self, &turn, state)));
        self.consume_retained_cursor_entry(&turn);
        match outcome {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    /// Adopt one callback answer into the fold cursor under the active limit.
    /// The precheck projects the true peak coexistence: the clone that will
    /// replace `current` (bounded by the answer's proxy, conservative where
    /// a clone collapses string capacities), the answer itself until it
    /// settles into history, and the history capacity growth of the push.
    /// Only the replaced current, the two additions and the new backing
    /// slots change the trace. A step never revisits the earlier history.
    #[doc(hidden)]
    pub fn adopt_fold_list_step(
        &mut self,
        turn: &RetainedCursorTurn,
        fold: &mut Fold,
        answer: Expr,
    ) -> Result<(), EvalError> {
        // The turn is verified before any effect: a refusal (stale,
        // replayed or superseded turn) leaves the fold untouched.
        if self.retained_cursor_bytes(turn).is_none() {
            return Err(cursor_drift());
        }
        let pushed = retained_expr_bytes(&answer);
        let projection = pushed
            .checked_mul(2)
            .and_then(|bytes| bytes.checked_add(history_growth_bound(&fold.history)))
            .ok_or_else(|| match self.current_memory_limit {
                Some(limit) => EvalError::MemoryConstraintExceeded { limit },
                None => cursor_accounting_drift(),
            })?;
        self.enforce_active_memory_limit_for_projected_bytes(projection)?;
        let current = answer.clone();
        let cloned = retained_expr_bytes(&current);
        let released = fold.current.as_ref().map_or(0, retained_expr_bytes);
        let capacity = fold.history.capacity();
        fold.current = Some(current);
        fold.history.push(answer);
        let growth = (fold.history.capacity() - capacity) * size_of::<Expr>();
        let added = pushed
            .checked_add(cloned)
            .and_then(|bytes| bytes.checked_add(growth))
            .ok_or_else(cursor_accounting_drift)?;
        self.reconcile_retained_cursor(turn, released, added)
    }

    /// Publish the FoldList result: the history moves out of the cursor into
    /// the returned expression, and its whole contribution leaves the entry.
    /// The caller's native return path charges the published result.
    #[doc(hidden)]
    pub fn take_fold_list_result(
        &mut self,
        turn: &RetainedCursorTurn,
        fold: &mut Fold,
    ) -> Result<Expr, EvalError> {
        // Verified before the take: a refusal leaves the history in place.
        if self.retained_cursor_bytes(turn).is_none() {
            return Err(cursor_drift());
        }
        // Vec's trace covers the elements. Prepared separately traces every
        // slot of its backing, including spare capacity.
        let moved = vm_payload_bytes(|v| {
            fold.history.trace_roots(v);
            v.visit_vm_capacity(fold.history.capacity(), size_of::<Expr>());
        });
        self.reconcile_retained_cursor(turn, moved, 0)?;
        let items = std::mem::take(&mut fold.history);
        Ok(Expr::call(system_expr("List"), items))
    }

    /// Transfer the entry's ownership to a parked frame at a real wait.
    /// Walk-verifies the recorded bytes against the state, pre-admits the
    /// typed frame shell the driver is about to allocate, and consumes the
    /// entry. A drift or shell refusal retires the recorded child suspension
    /// before the error returns, so the native return path preserves this
    /// error's identity and never leaves an open wait behind.
    #[doc(hidden)]
    pub fn freeze_retained_cursor<R, F>(
        &mut self,
        turn: &RetainedCursorTurn,
        state: &Arc<R>,
    ) -> Result<(), EvalError>
    where
        R: FrameRootTrace + Send + Sync + 'static,
        F: TypedFrame,
    {
        if let Err(error) = self.release_to_frame::<R, F>(turn, state.as_ref()) {
            // The borrowed VM can still hold child guards above the native
            // return slot. Detach those into the ordered drain too.
            if self.pending_suspension.as_ref().is_some() {
                self.discard_nested_input();
            }
            return Err(error);
        }
        Ok(())
    }

    /// Re-establish the entry after the resumed driver took its state back,
    /// before any further work on it. The emptied front is reconciled first
    /// so the payload leaves the maintained total before admission. A
    /// nested callback can have reused the drive's slot while we waited.
    /// Issue a fresh turn, owned by this resuming suspension's generation.
    #[doc(hidden)]
    pub fn reestablish_retained_cursor<R>(
        &mut self,
        state: &Arc<R>,
    ) -> Result<RetainedCursorTurn, EvalError>
    where
        R: FrameRootTrace + Send + Sync + 'static,
    {
        self.refresh_memory_owner(MemoryOwner::ResumingSuspension);
        let origin = CursorOrigin::Wake(
            self.resuming_suspension
                .as_ref()
                .map(|owner| owner.generation)
                .ok_or_else(|| {
                    EvalError::VmError("retained cursor resumed outside a wake".into())
                })?,
        );
        self.begin_retained_cursor(state.as_ref(), origin)
    }

    /// Transfer the entry to a successor frame at a second wait. The op does
    /// the accounting half only: walk-verify, pre-admit the successor's
    /// shell, consume the entry, and hand the state to the driver's frame
    /// constructor. Installing the returned frame is the unchanged action
    /// path's single `push_front_typed`; this op never touches a queue.
    #[doc(hidden)]
    pub fn transfer_retained_cursor<R, F>(
        &mut self,
        turn: &RetainedCursorTurn,
        state: Arc<R>,
        successor: impl FnOnce(Arc<R>) -> F,
    ) -> Result<F, EvalError>
    where
        R: FrameRootTrace + Send + Sync + 'static,
        F: TypedFrame,
    {
        self.release_to_frame::<R, F>(turn, state.as_ref())?;
        Ok(successor(state))
    }

    /// Both transfers hand off a single owner. Leave it live for its guard
    /// on refusal, and release it before the driver can build the new frame.
    fn release_to_frame<R: FrameRootTrace, F: TypedFrame>(
        &mut self,
        turn: &RetainedCursorTurn,
        state: &R,
    ) -> Result<(), EvalError> {
        let Some(recorded) = self.retained_cursor_bytes(turn) else {
            return Err(cursor_drift());
        };
        if recorded != Self::walk_retained_cursor(state) {
            return Err(cursor_accounting_drift());
        }
        self.enforce_active_memory_limit_for_projected_bytes(typed_allocation_bytes::<F>())?;
        self.consume_retained_cursor_entry(turn);
        Ok(())
    }
}
