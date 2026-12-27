use super::super::request_errors::{
    session_request_error_from_eval_error, session_request_error_from_eval_error_with_source,
};
use super::*;

/// One clock stamps every session output list, so one mark names the cut on
/// all four channels.
#[derive(Clone, Copy, Debug)]
pub(super) struct RequestCheckpoint {
    pub(super) mark: OutputMark,
}

impl RequestCheckpoint {
    pub(super) fn new(session: &Session) -> Self {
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
    pub(super) fn take_pending_report(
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

    pub(super) fn store_pending_request(&mut self, request: PendingRequest) {
        self.pending_request = Some(request);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::PendingRequest,
        );
    }

    /// Publishes through the current mark, then splits the session lists once
    /// at the admission mark. `$MessageList` keeps that session suffix.
    pub(super) fn finish_reported_success(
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
    pub(super) fn finish_suspended_request(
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

    pub(super) fn finish_request_failure(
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

    pub(super) fn finish_completed_request_failure(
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

    pub(super) fn release_request_session_output(&mut self, mark: OutputMark) {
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
}
