use super::super::*;
use super::request_errors::{
    no_suspended_evaluation_failure, request_syntax_failure, session_request_error_from_eval_error,
    session_request_error_from_eval_error_with_source,
};
use crate::runtime::accounting_mode::RetentionLease;
use crate::runtime::model::OutputMark;
use crate::suspended_request_error;
use std::num::NonZeroU64;

mod ordered;
mod publication;
mod retirement;

type OrderCollector<'a> = Option<&'a mut StreamOrder>;

/// One clock stamps every session output list, so one mark names the cut on
/// all four channels.
#[derive(Clone, Copy, Debug)]
struct RequestCheckpoint {
    mark: OutputMark,
}

enum ResumeRequest<I> {
    Input(I),
    Paused,
}

impl RequestCheckpoint {
    fn new(session: &Session) -> Self {
        Self {
            mark: session.output_mark(),
        }
    }
}

impl Session {
    /// Removes the waiting report, whichever variant stored it. Every request
    /// route stores one when it returns `InputRequired`. A suspension that the
    /// non-request `eval_text`, `eval_script` or `eval_file` left has none: no
    /// response reported anything for it, so its retirement admits fresh at
    /// this clock (`cancelled_request_retires_a_non_request_suspension`).
    fn take_pending_report(
        &mut self,
        delivery: OrderCollector<'_>,
    ) -> (RequestCheckpoint, ReportedOutput) {
        let taken = match self.pending_request.take() {
            Some(pending) => {
                let report = pending.into_report(delivery);
                (RequestCheckpoint { mark: report.mark }, report.reported)
            }
            None => {
                let checkpoint = RequestCheckpoint::new(self);
                (checkpoint, ReportedOutput::at(checkpoint.mark))
            }
        };
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
        );
        taken
    }

    /// Takes the parked report with its owner token, publishing nothing. The
    /// two retirement authorities read the ticket identity here, so a retired
    /// report can finish only the ticket it names.
    pub(in crate::runtime) fn take_pending_report_owner(&mut self) -> Option<ReportOwner> {
        let owner = self
            .pending_request
            .take()
            .map(|pending| pending.report().owner);
        if owner.is_some() {
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
            );
        }
        owner
    }

    fn store_pending_request(&mut self, request: PendingRequest) {
        self.pending_request = Some(request);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
        );
    }

    #[doc(hidden)]
    pub fn finish_cancelled_pending_evaluation_request(
        &mut self,
    ) -> Result<Option<SessionEvalResponse>, SessionRequestFailure> {
        self.retire_cancelled(None)
    }

    #[doc(hidden)]
    pub fn reject_overlapping_evaluation_request(&self) -> Result<(), SessionRequestFailure> {
        if self.pending_suspension_generation().is_none() {
            return Ok(());
        }

        let message = "cannot start a new evaluation while the session is waiting for host input; call resume_with_input or reset first";
        let message = if self.vm_paused() {
            "cannot start a new evaluation while the VM is paused at an instruction"
        } else {
            message
        };
        Err(SessionRequestFailure {
            error: SessionRequestError::Other {
                message: message.to_string(),
            },
            messages: Vec::new(),
            prints: Vec::new(),
            trace: Vec::new(),
        })
    }

    pub fn complete_request(&self, prefix: &str) -> SessionCompletionResponse {
        let prefix = prefix.trim().to_string();
        let matches = self.complete_symbol_prefix(&prefix);

        SessionCompletionResponse { prefix, matches }
    }

    pub fn is_complete_request(&self, input: &str) -> SessionIsCompleteResponse {
        if input.trim().is_empty() {
            return SessionIsCompleteResponse {
                status: SessionCompletenessStatus::Complete,
                indent: None,
                diagnostic: None,
            };
        }

        match parse_with_diagnostics(input) {
            Ok(_) => SessionIsCompleteResponse {
                status: SessionCompletenessStatus::Complete,
                indent: None,
                diagnostic: None,
            },
            Err(diagnostic) => {
                let diagnostic = diagnostic.structured();

                if diagnostic.is_incomplete {
                    SessionIsCompleteResponse {
                        status: SessionCompletenessStatus::Incomplete,
                        indent: Some(suggest_continuation_indent(input)),
                        diagnostic: Some(diagnostic),
                    }
                } else {
                    SessionIsCompleteResponse {
                        status: SessionCompletenessStatus::Invalid,
                        indent: None,
                        diagnostic: Some(diagnostic),
                    }
                }
            }
        }
    }

    pub fn parse_request(
        &self,
        input: &str,
    ) -> Result<SessionParseResponse, SessionRequestFailure> {
        let parsed = parse_with_diagnostics(input).map_err(request_syntax_failure)?;
        Ok(SessionParseResponse { parsed })
    }

    pub fn lower_request(
        &mut self,
        input: &str,
    ) -> Result<SessionLowerResponse, SessionRequestFailure> {
        let checkpoint = RequestCheckpoint::new(self);
        let parsed = parse_with_diagnostics(input).map_err(request_syntax_failure)?;
        let expr = self.lower_syntax_expr(parsed.syntax()).map_err(|err| {
            self.finish_request_failure(None, checkpoint, ReportedOutput::at(checkpoint.mark), err)
        })?;

        Ok(SessionLowerResponse { expr })
    }

    pub fn eval_request(
        &mut self,
        input: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_request_admitted(None, input, None)
    }

    fn eval_request_admitted(
        &mut self,
        mut delivery: OrderCollector<'_>,
        input: &str,
        installed: Option<NonZeroU64>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
            return Ok(cancelled);
        }
        self.reject_overlapping_evaluation_request()?;
        let promoted = self.activate_pending_accepted_request()?;
        self.begin_top_level_interrupt_budget();
        let owner = admission_owner(installed, promoted);
        let checkpoint = RequestCheckpoint::new(self);
        let reported = ReportedOutput::at(checkpoint.mark);
        if self.cancels_owned_request(owner) {
            return self.finish_cancelled_active_request(delivery, checkpoint, reported, owner);
        }
        let result = (|| {
            let parsed = parse_with_diagnostics(input).map_err(request_syntax_failure)?;
            let expr = self.lower_syntax_expr(parsed.syntax()).map_err(|err| {
                self.finish_request_failure(
                    delivery.as_deref_mut(),
                    checkpoint,
                    ReportedOutput::at(checkpoint.mark),
                    err,
                )
            })?;

            self.eval_expr_request_from_checkpoint(
                delivery.as_deref_mut(),
                expr,
                checkpoint,
                reported,
                owner,
            )
        })();
        self.finish_accepted_value_request(delivery, result, owner)
    }

    /// Evaluates an already-built expression through the top-level request protocol.
    ///
    /// The expression is evaluated as-is: no lowering pass runs, so callers are
    /// responsible for supplying resolved symbols.
    pub fn eval_expr_request(
        &mut self,
        expr: Expr,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_expr_request_admitted(None, expr, None)
    }

    fn eval_expr_request_admitted(
        &mut self,
        mut delivery: OrderCollector<'_>,
        expr: Expr,
        installed: Option<NonZeroU64>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
            return Ok(cancelled);
        }
        self.reject_overlapping_evaluation_request()?;
        let promoted = self.activate_pending_accepted_request()?;
        self.begin_top_level_interrupt_budget();
        let owner = admission_owner(installed, promoted);
        let checkpoint = RequestCheckpoint::new(self);
        let reported = ReportedOutput::at(checkpoint.mark);
        if self.cancels_owned_request(owner) {
            return self.finish_cancelled_active_request(delivery, checkpoint, reported, owner);
        }

        let result = self.eval_expr_request_from_checkpoint(
            delivery.as_deref_mut(),
            expr,
            checkpoint,
            reported,
            owner,
        );
        self.finish_accepted_value_request(delivery, result, owner)
    }

    /// Evaluates source text under a previously accepted request identity.
    pub fn eval_accepted_request(
        &mut self,
        accepted: AcceptedRequest,
        input: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.check_pending_output_mode(false)?;
        let installed = Some(accepted.generation());
        self.install_accepted_request(accepted)?;
        self.eval_request_admitted(None, input, installed)
    }

    /// Evaluates an expression under a previously accepted request identity.
    pub fn eval_accepted_expr_request(
        &mut self,
        accepted: AcceptedRequest,
        expr: Expr,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.check_pending_output_mode(false)?;
        let installed = Some(accepted.generation());
        self.install_accepted_request(accepted)?;
        self.eval_expr_request_admitted(None, expr, installed)
    }

    fn eval_expr_request_from_checkpoint(
        &mut self,
        delivery: OrderCollector<'_>,
        expr: Expr,
        checkpoint: RequestCheckpoint,
        reported: ReportedOutput,
        owner: ReportOwner,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let previous_message_list_checkpoint = self
            .current_message_list_checkpoint
            .replace(checkpoint.mark);
        let previous_message_list_dirty =
            std::mem::replace(&mut self.current_message_list_dirty, false);
        let outcome = self.evaluate_vm_request(expr);
        let finalized = if self.has_continuation_fault() {
            Err(self.continuation_fault_outcome(outcome))
        } else {
            self.finalize_top_level_eval_value(outcome, checkpoint.mark)
        };
        self.current_message_list_checkpoint = previous_message_list_checkpoint;
        self.current_message_list_dirty = previous_message_list_dirty;
        let (value, termination) = match finalized {
            Ok(finalized) => finalized,
            Err(suspended_request_error!(EvalError)) => {
                return Err(self.finish_suspended_request(
                    delivery,
                    PendingRequest::Resumable(PendingReport {
                        mark: checkpoint.mark,
                        owner,
                        reported,
                    }),
                ));
            }
            Err(err) => {
                return Err(self.finish_request_failure(delivery, checkpoint, reported, err));
            }
        };

        Ok(self.finish_reported_success(delivery, checkpoint, reported, value, termination))
    }

    pub fn resume_eval_request_with_input(
        &mut self,
        input: impl Into<String>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.resume_eval_request_with_input_mode(None, input)
    }

    fn resume_eval_request_with_input_mode(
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

    fn resume_paused_vm_request_mode(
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
        let (outcome, converted) = match wake {
            ResumeRequest::Paused => (self.resume_vm_boundary(None::<String>), None),
            ResumeRequest::Input(line) => self.resume_vm_with_input(line),
        };
        drop(lease);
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

    pub fn eval_script_request(
        &mut self,
        source: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_script_request_admitted(None, source, None)
    }

    fn eval_script_request_admitted(
        &mut self,
        mut delivery: OrderCollector<'_>,
        source: &str,
        installed: Option<NonZeroU64>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
            return Ok(cancelled);
        }
        self.reject_overlapping_evaluation_request()?;
        let promoted = self.activate_pending_accepted_request()?;
        let owner = admission_owner(installed, promoted);
        let checkpoint = RequestCheckpoint::new(self);
        let reported = ReportedOutput::at(checkpoint.mark);

        let result = match self.eval_script_retaining_output(source) {
            Ok((value, termination)) => Ok(self.finish_reported_success(
                delivery.as_deref_mut(),
                checkpoint,
                reported,
                value,
                termination,
            )),
            Err(suspended_request_error!(EvalError)) => Err(self.finish_suspended_request(
                delivery.as_deref_mut(),
                PendingRequest::Batch(PendingReport {
                    mark: checkpoint.mark,
                    owner,
                    reported,
                }),
            )),
            Err(err) => Err(self.finish_completed_request_failure(
                delivery.as_deref_mut(),
                checkpoint,
                reported,
                Some(source),
                err,
            )),
        };
        self.finish_accepted_value_request(delivery, result, owner)
    }

    /// Evaluates a script under one previously accepted request identity.
    pub fn eval_accepted_script_request(
        &mut self,
        accepted: AcceptedRequest,
        source: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.check_pending_output_mode(false)?;
        let installed = Some(accepted.generation());
        self.install_accepted_request(accepted)?;
        self.eval_script_request_admitted(None, source, installed)
    }

    pub fn eval_file_request(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_file_request_admitted(None, path.as_ref(), None)
    }

    fn eval_file_request_admitted(
        &mut self,
        mut delivery: OrderCollector<'_>,
        path: &Path,
        installed: Option<NonZeroU64>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if let Some(cancelled) = self.retire_cancelled(delivery.as_deref_mut())? {
            return Ok(cancelled);
        }
        self.reject_overlapping_evaluation_request()?;
        let promoted = self.activate_pending_accepted_request()?;
        let owner = admission_owner(installed, promoted);
        let checkpoint = RequestCheckpoint::new(self);
        let reported = ReportedOutput::at(checkpoint.mark);

        let result = match self.eval_file_retaining_output(path) {
            Ok((value, termination)) => Ok(self.finish_reported_success(
                delivery.as_deref_mut(),
                checkpoint,
                reported,
                value,
                termination,
            )),
            Err(suspended_request_error!(EvalError)) => Err(self.finish_suspended_request(
                delivery.as_deref_mut(),
                PendingRequest::Batch(PendingReport {
                    mark: checkpoint.mark,
                    owner,
                    reported,
                }),
            )),
            Err(err) => {
                let source = match &err {
                    EvalError::Syntax { .. } => self
                        .file_io()
                        .and_then(|file_io| file_io.read_to_string(path).ok()),
                    _ => None,
                };

                Err(self.finish_completed_request_failure(
                    delivery.as_deref_mut(),
                    checkpoint,
                    reported,
                    source.as_deref(),
                    err,
                ))
            }
        };
        self.finish_accepted_file_request(delivery, result, owner)
    }

    /// Evaluates a file under one previously accepted request identity.
    pub fn eval_accepted_file_request(
        &mut self,
        accepted: AcceptedRequest,
        path: impl AsRef<Path>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.check_pending_output_mode(false)?;
        let installed = Some(accepted.generation());
        self.install_accepted_request(accepted)?;
        self.eval_file_request_admitted(None, path.as_ref(), installed)
    }

    pub fn inspect_request(&self, name: &str) -> Option<SessionInspectResponse> {
        let info = self.inspect(name)?;
        let definitions = self.inspect_definition_catalog(name).unwrap_or_default();
        let message_catalog = self.inspect_message_catalog(Some(name)).unwrap_or_default();

        Some(SessionInspectResponse {
            info,
            definitions,
            message_catalog,
        })
    }

    /// Publishes through the current mark, then splits the session lists once
    /// at the admission mark. `$MessageList` keeps that session suffix.
    fn finish_reported_success(
        &mut self,
        delivery: OrderCollector<'_>,
        checkpoint: RequestCheckpoint,
        mut reported: ReportedOutput,
        value: Expr,
        termination: Option<EvalTerminationReason>,
    ) -> SessionEvalResponse {
        // The output clock advances for all four logs, including suppressed
        // output and writer lines, and never rewinds on restore. An unchanged
        // clock since admission means there is nothing to publish or split.
        // A previous $MessageList or a pending owner still needs releasing.
        if self.output_mark() != checkpoint.mark
            || self.last_message_list.capacity() != 0
            || self.pending_request.is_some()
        {
            self.publish_reported_now(delivery, &mut reported);
            self.release_request_session_output(checkpoint.mark);
        }
        SessionEvalResponse {
            value,
            termination,
            messages: reported.messages,
            prints: reported.prints,
            trace: reported.trace,
        }
    }

    /// A pause publishes each channel through its own boundary and keeps the
    /// reported prefix for a later completion or cancellation.
    fn finish_suspended_request(
        &mut self,
        mut delivery: OrderCollector<'_>,
        mut request: PendingRequest,
    ) -> SessionRequestFailure {
        let report = request.report_mut();
        let (messages, prints, trace) = if self.output_mark() == report.mark
            && self.last_message_list.capacity() == 0
        {
            // No output since admission. Even the frame walk can be skipped.
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            // One walk of the pending frames serves publication and $MessageList.
            let boundary = self.pending_output_boundary();
            self.publish_reported_boundary(delivery.as_deref_mut(), &mut report.reported, boundary);
            self.last_message_list = self.messages_through(report.mark, boundary.messages);
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::LastMessageList,
            );
            (
                report.reported.messages.clone(),
                report.reported.prints.clone(),
                report.reported.trace.clone(),
            )
        };
        self.store_pending_request(request.with_order(delivery));
        SessionRequestFailure {
            error: match self {
                session if session.vm_paused() => SessionRequestError::Paused,
                session => SessionRequestError::InputRequired {
                    request: session
                        .pending_input_request()
                        .cloned()
                        .expect("input suspension should record the pending request"),
                },
            },
            messages,
            prints,
            trace,
        }
    }

    fn finish_request_failure(
        &mut self,
        delivery: OrderCollector<'_>,
        checkpoint: RequestCheckpoint,
        mut reported: ReportedOutput,
        err: EvalError,
    ) -> SessionRequestFailure {
        self.emit_non_loader_eval_message(checkpoint.mark, &err);
        self.emit_top_level_control_flow_messages(&err);
        self.publish_reported_now(delivery, &mut reported);
        self.record_unsplit_request_view(checkpoint.mark);

        SessionRequestFailure {
            error: session_request_error_from_eval_error(&err),
            messages: reported.messages,
            prints: reported.prints,
            trace: reported.trace,
        }
    }

    fn finish_completed_request_failure(
        &mut self,
        delivery: OrderCollector<'_>,
        checkpoint: RequestCheckpoint,
        mut reported: ReportedOutput,
        source: Option<&str>,
        err: EvalError,
    ) -> SessionRequestFailure {
        self.publish_reported_now(delivery, &mut reported);
        self.record_unsplit_request_view(checkpoint.mark);

        SessionRequestFailure {
            error: session_request_error_from_eval_error_with_source(&err, source),
            messages: reported.messages,
            prints: reported.prints,
            trace: reported.trace,
        }
    }

    fn record_unsplit_request_view(&mut self, mark: OutputMark) {
        self.last_message_list = self.messages.after_vec(mark);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::LastMessageList,
        );
        self.handled_non_loader_eval_errors.truncate_after(mark);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::HandledNonLoaderEvalErrors,
        );
    }

    fn release_request_session_output(&mut self, mark: OutputMark) {
        let session_messages = self.split_accounted_messages(mark);
        self.last_message_list = session_messages;
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::LastMessageList,
        );
        let _prints = self.split_accounted_prints(mark);
        self.handled_non_loader_eval_errors.truncate_after(mark);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::HandledNonLoaderEvalErrors,
        );
        self.pending_request = None;
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
        );
    }

    /// One terminal packaging boundary for evaluation, batch, restore and
    /// cancellation outcomes. Admission rejections never reach this boundary:
    /// they must leave the unrelated, already pending request installed.
    #[inline]
    pub(super) fn package_eval_request_outcome(
        &self,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        #[cfg(any(debug_assertions, test))]
        if !matches!(
            &result,
            Err(SessionRequestFailure {
                error: suspended_request_error!(SessionRequestError),
                ..
            })
        ) {
            // This includes public script, file and restore requests.
            // Admission has succeeded. A terminal outcome, even a failure
            // or cancellation, must have retired all of its owners. The VM
            // also checks a native handler that suppresses its child's wait
            // before discarding the invalid return slot. Otherwise disposing
            // of that slot would silently erase the leaked owner.
            self.assert_terminal_request_owners();
        }
        result
    }
}

/// The ticket identity of a driver admission: the ticket this admission
/// installed or promoted for itself, or no ticket at all. An inherited or
/// foreign active ticket contributes nothing - that admission is plain, and
/// its report retires with no ticket finish.
fn admission_owner(installed: Option<NonZeroU64>, promoted: Option<NonZeroU64>) -> ReportOwner {
    match installed.or(promoted) {
        Some(generation) => ReportOwner::ticketed(generation),
        None => ReportOwner::plain(),
    }
}

fn suggest_continuation_indent(input: &str) -> String {
    let base_indent = input
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| {
            line.chars()
                .take_while(|ch| ch.is_whitespace())
                .collect::<String>()
        })
        .unwrap_or_default();

    format!("{base_indent}  ")
}

impl Session {
    #[cfg(any(debug_assertions, test))]
    pub(in crate::runtime) fn assert_terminal_request_owners(&self) {
        assert!(
            self.pending_suspension.is_none()
                && self.resuming_suspension.is_none()
                && self.abandonment_worklist.is_empty()
                && !self.abandonment_active
                && self.pending_input_request.is_none()
                && self.pending_request.is_none(),
            "terminal request outcome retained a suspension owner"
        );
    }
}
