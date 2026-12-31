//! VM wakeup for a machine with native callers or diagnostic boundaries.
//! Keep the consumer at the front through decoding and execution. A bad
//! carrier abandons that same rooted consumer before its caller suffix.
use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;

enum Transition {
    Complete(Result<Slot, EvalError>),
    Evaluate(Expr, Arc<DynSuspensionFrame>),
    EvaluateTyped(Expr, Arc<dyn ErasedFrame>),
    Finish(Box<dyn PureFrameFinalizer>),
    FinishTyped(Box<dyn super::super::typed::ErasedFinalizer>),
}

impl Session {
    /// Keep the enclosing guest lists charged from reply conversion through
    /// the last receiver, including a slot fault's abandonment worklist.
    pub(super) fn wake_vm_slots<O: SlotValue>(
        &mut self,
        receive: impl FnOnce(&mut Self) -> Result<Expr, EvalError>,
    ) -> Result<Result<O, EvalError>, DriverFault> {
        let outcome = receive(self).map(Slot::Value);
        let result = if self
            .resuming_suspension
            .as_ref()
            .is_some_and(|s| s.frames.is_profiled())
        {
            self.wake_receivers::<O, profile_mode::Profiled>(outcome)
        } else {
            self.wake_receivers::<O, profile_mode::Ordinary>(outcome)
        };
        if result.is_err() {
            self.unwind_continuation_fault();
        }
        result
    }

    fn wake_receivers<O: SlotValue, M: profile_mode::Mode>(
        &mut self,
        mut outcome: Result<Slot, EvalError>,
    ) -> Result<Result<O, EvalError>, DriverFault> {
        loop {
            let profile_context = M::resume(self, &outcome);
            let Some(cell) = self
                .resuming_suspension
                .as_ref()
                .and_then(SuspendedEvaluation::front)
            else {
                return decode_completion::<O>(outcome)
                    .map_err(|failure| self.record_slot_fault(failure));
            };
            let context = cell.context;
            let receiver = match cell.payload {
                EntryRef::Value(slot) => Entry::Value(slot.clone()),
                EntryRef::Typed(frame) => Entry::Typed(Arc::clone(frame)),
                #[cfg(any(test, feature = "test-continuation-slots"))]
                EntryRef::CheckedValue => Entry::CheckedValue,
            };
            self.restore_resume_context(context);
            #[cfg(test)]
            self.record_context_for_test(if receiver.as_ref().is_check() {
                "return"
            } else {
                "frame"
            });

            let transition = self.deliver_slot(receiver, outcome)?;
            let completed = self
                .resuming_suspension
                .as_mut()
                .and_then(SuspendedEvaluation::consume_receiver);
            self.refresh_memory_owner(MemoryOwner::ResumingSuspension);
            drop(completed);

            // Finalizers may require unique ownership of the old payload.
            // Install the next consumer before entering a nested VM child.
            outcome = match transition {
                Transition::Complete(result) => result,
                Transition::Finish(finalizer) => finalizer.finish().map(Slot::Value),
                Transition::FinishTyped(finalizer) => finalizer.finish(),
                Transition::Evaluate(expr, next_frame) => {
                    self.evaluate_for_receiver(expr, |frames, context| {
                        frames.push_front(context, ValueSlot::Native(next_frame));
                    })
                }
                Transition::EvaluateTyped(expr, next) => {
                    self.evaluate_for_receiver(expr, |frames, context| {
                        frames.push_front_typed(context, next);
                    })
                }
            };

            if let Err(EvalError::InputRequired { request }) = &outcome {
                M::pause(&profile_context);
                self.pending_input_request = Some(request.clone());
                self.refresh_memory_owner(MemoryOwner::PendingInputRequest);
                return Ok(self
                    .park_vm_caller_suffix()
                    .and(Err(EvalError::InputRequired {
                        request: request.clone(),
                    })));
            }
            if matches!(outcome, Err(EvalError::VmPaused)) {
                M::pause(&profile_context);
                return Ok(self.park_vm_caller_suffix().and(Err(EvalError::VmPaused)));
            }
        }
    }

    fn deliver_slot(
        &mut self,
        receiver: Entry,
        mut outcome: Result<Slot, EvalError>,
    ) -> Result<Transition, DriverFault> {
        // The checked witness deliberately exercises exact decoding before
        // success checks. Real callbacks first re-arm this native segment.
        if !receiver.as_ref().is_check() {
            let native_check = self.poll_resumed_native_stack();
            outcome = outcome.and_then(|value| native_check.map(|()| value));
        }
        match receiver {
            Entry::Typed(frame) => match frame.resume(self, &mut outcome) {
                Action::DecodeFailure(failure) => Err(self.record_slot_fault(failure)),
                Action::Complete(result) => Ok(Transition::Complete(result)),
                Action::Evaluate { expr, next } => Ok(Transition::EvaluateTyped(expr, next)),
                Action::Finalize(finalizer) => Ok(Transition::FinishTyped(finalizer)),
            },
            Entry::Value(slot) => {
                let input = decode_completion::<Expr>(outcome)
                    .map_err(|failure| self.record_slot_fault(failure))?;
                match slot {
                    ValueSlot::Vm(machine) => Ok(Transition::Complete(
                        machine.wake(self, input).map(Slot::Value),
                    )),
                    ValueSlot::Native(frame) => Ok(match frame.resume(self, input) {
                        FrameAction::Complete(result) => {
                            Transition::Complete(result.map(Slot::Value))
                        }
                        FrameAction::Evaluate { expr, next_frame } => {
                            Transition::Evaluate(expr, next_frame)
                        }
                        FrameAction::Finalize(finalizer) => Transition::Finish(finalizer),
                    }),
                }
            }
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Entry::CheckedValue => {
                let input = decode_completion::<Expr>(outcome)
                    .map_err(|failure| self.record_slot_fault(failure))?;
                Ok(Transition::Complete(input.and_then(|value| {
                    self.enforce_active_resource_limits_for_expr(&value)?;
                    Ok(Slot::Value(value))
                })))
            }
        }
    }

    fn evaluate_for_receiver(
        &mut self,
        expr: Expr,
        install: impl FnOnce(&mut FrameStorage, ResumeContext),
    ) -> Result<Slot, EvalError> {
        let context = self.resume_context();
        let owner = self
            .resuming_suspension
            .as_mut()
            .ok_or_else(|| EvalError::VmError("missing VM caller queue".into()))?;
        install(&mut owner.frames, context);
        self.refresh_memory_owner(MemoryOwner::ResumingSuspension);
        self.poll_resumed_native_stack()
            .and_then(|()| self.evaluate(expr))
            .map(Slot::Value)
    }
}

impl Session {
    /// Growth diagnostics only. A native callback may perform its first
    /// preflight after an option or other guest child supplied its answer.
    /// Only that callback can credit its adjacent VM caller. Host work
    /// has no resuming owner and nested evaluations run in a VM segment.
    #[cold]
    #[inline(never)]
    pub(in crate::runtime) fn credit_resumed_projection(&self) {
        let Some(owner) = &self.resuming_suspension else {
            return;
        };
        if self.abandonment_active || !self.engine.between_segments() {
            return;
        }
        if !matches!(
            owner.front().map(|f| f.payload),
            Some(EntryRef::Typed(_) | EntryRef::Value(ValueSlot::Native(_)))
        ) {
            return;
        }
        let mut index = 0usize;
        owner.frames.visit(|frame| {
            if index == 1 {
                if let EntryRef::Value(ValueSlot::Vm(caller)) = frame {
                    caller.credit_projection();
                }
            }
            index += 1;
        });
    }
}
