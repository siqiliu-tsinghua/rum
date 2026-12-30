use super::super::request_errors::no_suspended_evaluation_failure;
use super::*;
use crate::runtime::accounting_mode::RetentionLease;

enum ResumeRequest<I> {
    Input(I),
    Paused,
}

impl Session {
    pub fn resume_eval_request_with_input(
        &mut self,
        input: impl Into<String>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.resume_eval_request_with_input_mode(None, input)
    }

    pub(super) fn resume_eval_request_with_input_mode(
        &mut self,
        mut delivery: OrderCollector<'_>,
        input: impl Into<String>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if self.vm_paused() {
            return Err(no_suspended_evaluation_failure());
        }
        if self.pending_suspension_generation().is_some() {
            if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
                return Ok(cancelled);
            }
        }
        let pending = self.take_resumable_report(delivery.as_deref_mut())?;
        self.engine.resume_step(false);
        let result = self.resume_eval_request_from_checkpoint(
            delivery,
            ResumeRequest::Input(input),
            pending,
        );
        self.package_eval_request_outcome(result)
    }

    /// Continues an instruction pause. A single step grants exactly one opcode.
    pub fn resume_paused_vm_request(
        &mut self,
        single_step: bool,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.resume_paused_vm_request_mode(None, single_step)
    }

    pub(super) fn resume_paused_vm_request_mode(
        &mut self,
        mut delivery: OrderCollector<'_>,
        single_step: bool,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if !self.vm_paused() {
            return Err(no_suspended_evaluation_failure());
        }
        if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
            return Ok(cancelled);
        }
        let pending = self.take_resumable_report(delivery.as_deref_mut())?;
        self.engine.resume_step(single_step);
        let result = self.resume_eval_request_from_checkpoint(
            delivery,
            ResumeRequest::<String>::Paused,
            pending,
        );
        self.package_eval_request_outcome(result)
    }

    fn take_resumable_report(
        &mut self,
        delivery: OrderCollector<'_>,
    ) -> Result<(PendingReport, Option<RetentionLease>), SessionRequestFailure> {
        // Check both the protocol and delivery mode before taking any owner.
        self.check_pending_output_mode(delivery.is_some())?;
        if !matches!(
            self.pending_request,
            Some(PendingRequest::Resumable(_) | PendingRequest::Ordered { batch: false, .. })
        ) {
            return Err(no_suspended_evaluation_failure());
        }
        let lease = delivery.as_ref().and_then(|_| self.ordered_report_lease());
        let pending = self
            .pending_request
            .take()
            .ok_or_else(no_suspended_evaluation_failure)?;
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
        );
        Ok((pending.into_report(delivery), lease))
    }

    fn resume_eval_request_from_checkpoint(
        &mut self,
        mut delivery: OrderCollector<'_>,
        wake: ResumeRequest<impl Into<String>>,
        (pending, lease): (PendingReport, Option<RetentionLease>),
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let checkpoint = RequestCheckpoint { mark: pending.mark };
        let owner = pending.owner;
        let reported = pending.reported;
        let previous_message_list_checkpoint = self
            .current_message_list_checkpoint
            .replace(checkpoint.mark);
        let previous_message_list_dirty = std::mem::replace(
            &mut self.current_message_list_dirty,
            self.messages.has_after(checkpoint.mark),
        );
        let (reported, (outcome, converted)) = self
            .with_active_report(reported, lease, |s| match wake {
                ResumeRequest::Paused => (s.resume_vm_boundary(None::<String>), None),
                ResumeRequest::Input(line) => s.resume_vm_with_input(line),
            })
            .ok_or_else(no_suspended_evaluation_failure)?;
        let input = converted.as_deref();
        let outcome = match outcome {
            Err(error @ suspended_request_error!(EvalError)) => {
                if self.cancels_owned_request(owner) || self.pending_accepted_request_is_cancelled()
                {
                    // The wait re-parked while the reservation that adopted it
                    // was cancelled: this resume retires it now, promoting
                    // the reservation in this same call so it can never bind
                    // or cancel a later request.
                    self.store_pending_request(
                        PendingRequest::Resumable(PendingReport {
                            mark: checkpoint.mark,
                            owner,
                            reported,
                        })
                        .with_order(delivery.as_deref_mut()),
                    );
                    return self
                        .retire_cancelled(delivery)?
                        .ok_or_else(|| SessionRequestFailure {
                            error: SessionRequestError::Other {
                                message: "cancelled suspension was not available for abandonment"
                                    .to_string(),
                            },
                            messages: Vec::new(),
                            prints: Vec::new(),
                            trace: Vec::new(),
                        });
                }
                Err(error)
            }
            outcome => {
                if self.finish_report_owner_ticket(owner) {
                    Err(EvalError::Cancelled)
                } else {
                    // The wait closed while the reservation that adopted it
                    // was cancelled: the cancel dies with the wait and must
                    // never bind or cancel a later request.
                    self.finish_cancelled_pending_reservation();
                    outcome
                }
            }
        };
        let finalized = if self.has_continuation_fault() {
            Err(self.continuation_fault_outcome(outcome))
        } else {
            self.finalize_top_level_eval_value(outcome, checkpoint.mark)
        };
        self.current_message_list_checkpoint = previous_message_list_checkpoint;
        self.current_message_list_dirty = previous_message_list_dirty;
        match finalized {
            Ok((value, termination)) => Ok(self.finish_reported_success(
                delivery,
                checkpoint,
                reported,
                value,
                termination,
            )),
            Err(suspended_request_error!(EvalError)) => Err(self.finish_suspended_request(
                delivery,
                PendingRequest::Resumable(PendingReport {
                    mark: checkpoint.mark,
                    owner,
                    reported,
                }),
            )),
            Err(err @ EvalError::Syntax { .. }) => {
                Err(self
                    .finish_completed_request_failure(delivery, checkpoint, reported, input, err))
            }
            Err(err) => Err(self.finish_request_failure(delivery, checkpoint, reported, err)),
        }
    }
}
