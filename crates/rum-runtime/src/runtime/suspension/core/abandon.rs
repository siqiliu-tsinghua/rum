//! Structural owner abandonment, shared by cancellation and slot faults.
use super::*;

impl Session {
    pub(in crate::runtime) fn abandon_pending_suspension(
        &mut self,
        reason: AbandonReason,
    ) -> AbandonReason {
        let pending = self.take_accounted_pending_suspension_for_abandon();
        // The retired certificate: the parked report with the ticket it
        // carries. A plain nested publisher's report retires without touching
        // the foreign active ticket; an owned report finishes only its own.
        let retired_owner = self.take_pending_report_owner();
        let Some(pending) = pending else {
            if let Some(owner) = retired_owner {
                self.finish_report_owner_ticket(owner);
            }
            return reason;
        };

        self.abandonment_worklist.push(pending);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::AbandonmentWorklist,
        );
        let reason = self.drain_abandonment_worklist(reason);
        if let Some(owner) = retired_owner {
            self.finish_report_owner_ticket(owner);
        }
        reason
    }

    pub(super) fn drain_abandonment_worklist(&mut self, reason: AbandonReason) -> AbandonReason {
        if self.abandonment_active {
            return reason;
        }
        let _entry = NativeStackEntry::enter();
        let _scope = crate::runtime::profiling::logical::ExecutionScope::enter(self);
        self.begin_ordered_abandonment(reason);
        // The drain's guest cleanups never take a debugger stop or step
        // debit: a parked cleanup would strand a suspension owner behind the
        // response. Terminal reasons closed the epoch above, so this mask
        // saves and restores that closed state; a continuing caller gets its
        // exact latch, step and paused flag back and owes its stop at the
        // next eligible boundary. A pause signalled during the drain
        // coalesces into the saved trigger.
        let saved_debugger_stops = self.engine.mask_debugger_stops();
        let previous_guest_form = self.guest_form;
        let saved_stack = self.replace_accounted_evaluation_stack(Vec::new());
        let saved_depth = self.evaluation_depth;
        self.evaluation_depth.restore(0);
        let mut skip_cleanups = false;
        let mut skipped = 0usize;
        while let Some(mut suspension) = self.abandonment_worklist.pop() {
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::AbandonmentWorklist,
            );
            debug_assert!(self.evaluation_stack.is_empty());
            self.replace_accounted_evaluation_stack(std::mem::take(&mut suspension.active_stack));
            if let Some(environment) = suspension.guest_form_environment.take() {
                environment.install(self);
            }
            if suspension.frames.is_profiled() {
                self.abandon_frames_profiled(suspension, reason, &mut skip_cleanups, &mut skipped);
            } else {
                self.abandon_frames::<profile_mode::Ordinary>(
                    suspension,
                    reason,
                    &mut skip_cleanups,
                    &mut skipped,
                );
            }

            self.clear_accounted_evaluation_stack();
            self.evaluation_depth.restore(0);
        }

        self.engine.restore_debugger_stops(saved_debugger_stops);
        self.replace_accounted_evaluation_stack(saved_stack);
        self.evaluation_depth = saved_depth;
        self.finish_ordered_abandonment(skipped);
        self.guest_form = previous_guest_form;
        // The drain's lending is over; give the retired request's charge
        // back rather than retain the lent-slot backing.
        self.release_lent_root_slots();
        reason
    }

    #[inline(always)]
    fn abandon_frames<M: profile_mode::Mode>(
        &mut self,
        mut suspension: SuspendedEvaluation,
        reason: AbandonReason,
        skip_cleanups: &mut bool,
        skipped: &mut usize,
    ) {
        loop {
            let _profile_context = M::abandon(&mut suspension, reason);
            let Some(cell) = suspension.take_front() else {
                break;
            };
            self.restore_resume_context(cell.context);
            let frame = cell.payload;
            self.rollback_capture_output(frame.output_boundary());
            let action = if suspension.is_empty() {
                frame.abandon(&mut AbandonmentContext {
                    session: self,
                    reason,
                })
            } else {
                // A guard's abandonment can finish a Module activation and
                // sweep while the rest of this popped suffix is only a Rust
                // local. Lend the remaining frames' roots for that call, the
                // same publication the cleanup requeue below relies on. The
                // lent slot is released before the frames move back.
                let lent = Arc::new(LentSuffixFrames(std::mem::replace(
                    &mut suspension.frames,
                    FrameStorage::new(),
                )));
                let action = self.with_lent_frame_roots(&lent, |session| {
                    frame.abandon(&mut AbandonmentContext { session, reason })
                });
                suspension.frames = Arc::try_unwrap(lent)
                    .unwrap_or_else(|_| panic!("lent suffix frames are released before reuse"))
                    .0;
                action
            };

            match action {
                FrameAbandonAction::Discard => {}
                FrameAbandonAction::EvaluateCleanup(cleanup) => {
                    if !suspension.is_empty() {
                        suspension.active_stack = self.evaluation_stack.clone();
                        suspension.guest_form_environment = self.capture_guest_form_environment();
                        self.abandonment_worklist.push(suspension);
                        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::AbandonmentWorklist);
                    }
                    if *skip_cleanups || self.drain_host_interrupt_pending() {
                        *skipped += 1;
                        *skip_cleanups = true;
                        self.clear_accounted_evaluation_stack();
                        self.evaluation_depth.restore(0);
                        break;
                    }
                    let entry_depth = self.evaluation_depth.get();
                    let report_mark = self.output_mark();
                    let cleanup_outcome = self.evaluate(cleanup.expr);
                    if matches!(cleanup_outcome, Err(EvalError::InputRequired { .. })) {
                        if let Some(nested) = self.take_accounted_pending_suspension_for_abandon() {
                            debug_assert!(
                                nested_front_is_deeper(&nested, entry_depth),
                                "a nested suspension requeued by a cleanup is deeper than the cleanup"
                            );
                            self.abandonment_worklist.push(nested);
                            self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::AbandonmentWorklist);
                        }
                        self.pending_request = None;
                        self.refresh_memory_owner(
                            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
                        );
                    }
                    let interrupted = self.drain_host_interrupt_pending();
                    if abandonment_reports_cleanup_error(reason) {
                        if let Some(error) = escaped_cleanup_error(&cleanup_outcome, interrupted) {
                            self.report_abandoned_cleanup_error(report_mark, error);
                        }
                    }
                    if interrupted {
                        *skip_cleanups = true;
                    }
                    self.clear_accounted_evaluation_stack();
                    self.evaluation_depth.restore(0);
                    break;
                }
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn abandon_frames_profiled(
        &mut self,
        suspension: SuspendedEvaluation,
        reason: AbandonReason,
        skip_cleanups: &mut bool,
        skipped: &mut usize,
    ) {
        self.abandon_frames::<profile_mode::Profiled>(suspension, reason, skip_cleanups, skipped);
    }

    /// The retirement ticket stays installed. Its first cancel is consumed
    /// here, before any cleanup, and the masked poll stays armed for a later
    /// cancel or the suspended request's own absolute deadline.
    ///
    /// A reason that terminates the request also closes its debugger epoch
    /// before the first drain: the cleanups owe no debugger stop or step, the
    /// pending pause latch dies with the request, and stale pause clones go
    /// inert for later requests.
    fn begin_ordered_abandonment(&mut self, reason: AbandonReason) {
        self.abandonment_active = true;
        if reason == AbandonReason::CancelledRequest {
            if let Some(accepted) = self.active_accepted_request.as_ref() {
                accepted.consume_cancellation();
            }
            self.interrupt_armed =
                self.eval_deadline.is_some() || self.active_accepted_request.is_some();
        }
        if matches!(
            reason,
            AbandonReason::CancelledRequest
                | AbandonReason::ContinuationSlotMismatch
                | AbandonReason::FailedSnapshotRestore
        ) {
            self.engine.close_debugger_epoch();
        }
    }

    fn finish_ordered_abandonment(&mut self, skipped: usize) {
        if skipped > 0 {
            self.push_message(
                "WithCleanup",
                "skipped",
                format!(
                    "Pending cleanups skipped because a host interrupt stopped the retirement: {skipped}."
                ),
            );
        }
        self.abandonment_active = false;
    }

    /// Cold, once per cleanup frame. An unconsumed cancel, or the suspended
    /// request's absolute deadline. A guest time-constraint deadline is not
    /// this signal.
    #[cold]
    #[inline(never)]
    fn drain_host_interrupt_pending(&self) -> bool {
        if self.active_accepted_request_is_cancelled() {
            return true;
        }
        self.eval_deadline
            .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    }
}

fn nested_front_is_deeper(nested: &SuspendedEvaluation, entry_depth: usize) -> bool {
    nested
        .frames
        .front()
        .is_some_and(|cell| cell.context.depth > entry_depth)
}

/// `CancelledRequest` and `ContinuationSlotMismatch` report an error that
/// escapes a cleanup. The other abandonment reasons do not.
fn abandonment_reports_cleanup_error(reason: AbandonReason) -> bool {
    match reason {
        AbandonReason::CancelledRequest | AbandonReason::ContinuationSlotMismatch => true,
        AbandonReason::FailedSnapshotRestore
        | AbandonReason::CheckpointRollbackDiscard
        | AbandonReason::SupersededOrQueuedInputDiscard
        | AbandonReason::HelperBestEffortDiscard => false,
    }
}

/// The error a cleanup let escape, or `None` for a value, a requeued input,
/// or the host interrupt that ended it.
fn escaped_cleanup_error(
    outcome: &Result<Expr, EvalError>,
    interrupted: bool,
) -> Option<&EvalError> {
    match outcome {
        Ok(_) | Err(EvalError::InputRequired { .. }) | Err(EvalError::Cancelled) => None,
        Err(EvalError::TimeConstraintExceeded) if interrupted => None,
        Err(error) => Some(error),
    }
}

impl Session {
    #[cold]
    #[inline(never)]
    fn report_abandoned_cleanup_error(
        &mut self,
        mark: crate::runtime::model::OutputMark,
        error: &EvalError,
    ) {
        if let EvalError::Exit { code } = error {
            self.push_message(
                "Exit",
                "abandoned",
                format!(
                    "Exit[{code}] in a cleanup was not honored because its request was being abandoned."
                ),
            );
            return;
        }
        self.emit_non_loader_eval_message(mark, error);
        self.emit_top_level_control_flow_messages(error);
    }
}

impl Session {
    /// Restore queued owners after a Rust panic. Skip every cleanup expression,
    /// even when the interruption happened inside the abandonment drain.
    #[cold]
    pub(in crate::runtime) fn unwind_vm_worklist(&mut self, active: Option<SuspendedEvaluation>) {
        use crate::runtime::debug_tools::resources::MemoryOwner;
        let reason = AbandonReason::HelperBestEffortDiscard;
        let mut skip = true;
        let mut skipped = 0;
        let (floor, prior) = if let Some(mut owner) = active {
            let floor = self.abandonment_worklist.len();
            owner.active_stack = self.replace_accounted_evaluation_stack(Vec::new());
            self.abandonment_worklist.push(owner);
            (floor, self.abandonment_active)
        } else {
            (0, false)
        };
        self.abandonment_active = true;
        while self.abandonment_worklist.len() > floor {
            let Some(mut owner) = self.abandonment_worklist.pop() else {
                break;
            };
            self.refresh_memory_owner(MemoryOwner::AbandonmentWorklist);
            self.replace_accounted_evaluation_stack(std::mem::take(&mut owner.active_stack));
            if let Some(environment) = owner.guest_form_environment.take() {
                environment.install(self);
            }
            if owner.frames.is_profiled() {
                self.abandon_frames_profiled(owner, reason, &mut skip, &mut skipped);
            } else {
                self.abandon_frames::<profile_mode::Ordinary>(
                    owner,
                    reason,
                    &mut skip,
                    &mut skipped,
                );
            }
        }
        self.abandonment_active = prior;
        self.release_lent_root_slots();
    }
}
