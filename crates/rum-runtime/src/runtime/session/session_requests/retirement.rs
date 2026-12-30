//! Ticket completion, late cancellation and its synthetic output. Ownership
//! decisions are shared by the buffered and ordered entry points.
use super::*;

impl Session {
    pub(super) fn retire_cancelled(
        &mut self,
        delivery: OrderCollector<'_>,
    ) -> Result<Option<SessionEvalResponse>, SessionRequestFailure> {
        self.retire_cancelled_with_notice(delivery, true)
    }

    /// The legacy CLI replaces cancellation with its input error. Omit only
    /// an actually appended runtime notice, even if cleanup disabled it.
    #[doc(hidden)]
    pub fn retire_unserviceable_input_request(
        &mut self,
    ) -> Result<Option<SessionEvalResponse>, SessionRequestFailure> {
        self.retire_cancelled_with_notice(None, false)
    }

    fn retire_cancelled_with_notice(
        &mut self,
        delivery: OrderCollector<'_>,
        include_notice: bool,
    ) -> Result<Option<SessionEvalResponse>, SessionRequestFailure> {
        self.check_pending_output_mode(delivery.is_some())?;
        let mut promoted_by_call = None;
        // Promote the idle pre-reservation only when its cancel is already
        // accepted and this call can therefore retire the pending work it
        // adopts. An uncancelled reservation stays pending, so a refused
        // overlap or an ordinary wake cannot install it as the session's
        // active ticket or leave it armed against a later request.
        if self.pending_request.is_some() && self.pending_accepted_request_is_cancelled() {
            promoted_by_call = self.activate_pending_accepted_request()?;
        }
        if !self.active_accepted_request_is_cancelled()
            || self.pending_suspension_generation().is_none()
        {
            return Ok(None);
        }

        // The cancelled ticket retires only its own work. Two parked adoptions
        // are lawful: a report-less owner keeps the frozen at-entry retirement,
        // and a ticket this call promoted - the reservation adopting the
        // pending work, as `request_cancel_handle` documents - is this
        // call's to finish with the pair. Any other parked report qualifies
        // only when its owner names the active ticket; a plain nested
        // publisher's report under a foreign ticket is not this ticket's work.
        let parked = self.pending_request.as_ref().map(PendingRequest::report);
        let retirement_owned = parked.is_none_or(|report| {
            promoted_by_call.is_some() || self.accepted_request_owned_by(report.owner)
        });
        if !retirement_owned {
            return Ok(None);
        }

        self.finish_cancelled_suspension(delivery, include_notice)
            .map(Some)
    }

    /// Both adoption at entry and cancellation racing a pause have qualified
    /// the ticket before reaching here. Move the prefix before abandonment
    /// clears the parked report and runs cleanup.
    fn finish_cancelled_suspension(
        &mut self,
        mut delivery: OrderCollector<'_>,
        include_notice: bool,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let lease = self.ordered_report_lease();
        let (checkpoint, reported) = self.take_pending_report(delivery.as_deref_mut());
        let (reported, _) = self
            .with_active_report(reported, lease, |s| {
                s.abandon_pending_suspension(AbandonReason::CancelledRequest)
            })
            .ok_or_else(super::super::request_errors::no_suspended_evaluation_failure)?;
        let accepted = self
            .take_active_accepted_request()
            .expect("a qualified cancellation retains its accepted ticket");
        let cancellation_won = accepted.finish();
        debug_assert!(cancellation_won);

        let response =
            self.finish_cancelled_eval_response(delivery, checkpoint, reported, include_notice);
        self.package_eval_request_outcome(Ok(response))
    }

    pub(super) fn finish_accepted_value_request(
        &mut self,
        delivery: OrderCollector<'_>,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
        owner: ReportOwner,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if matches!(
            &result,
            Err(SessionRequestFailure {
                error: suspended_request_error!(SessionRequestError),
                ..
            })
        ) {
            if !self.cancels_owned_request(owner) {
                return result;
            }

            // This unreturned pause cloned the raw report. Only the parked
            // copy needs to stay live (and charged) while cleanup runs.
            drop(result);
            return self.finish_cancelled_suspension(delivery, true);
        }

        let result = if self.finish_report_owner_ticket(owner) {
            self.force_cancelled_eval_result(delivery, result)
        } else {
            result
        };
        self.package_eval_request_outcome(result)
    }

    pub(super) fn finish_accepted_file_request(
        &mut self,
        delivery: OrderCollector<'_>,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
        owner: ReportOwner,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        if matches!(
            &result,
            Err(SessionRequestFailure {
                error: suspended_request_error!(SessionRequestError),
                ..
            })
        ) {
            return self.finish_accepted_value_request(delivery, result, owner);
        }
        let result = if self.finish_report_owner_ticket(owner) {
            self.force_cancelled_file_result(delivery, result)
        } else {
            result
        };
        self.package_eval_request_outcome(result)
    }

    pub(super) fn finish_cancelled_active_request(
        &mut self,
        delivery: OrderCollector<'_>,
        checkpoint: RequestCheckpoint,
        reported: ReportedOutput,
        owner: ReportOwner,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let cancellation_won = self.finish_report_owner_ticket(owner);
        debug_assert!(cancellation_won);
        // Zero guest work was cancelled at admission, so the request's
        // debugger epoch closes outright: a latch that never met an
        // instruction — an idle pre-arm bound to this aborted admission —
        // dies here instead of pausing the following request.
        self.engine.close_debugger_epoch();
        let response = self.finish_cancelled_eval_response(delivery, checkpoint, reported, true);
        self.package_eval_request_outcome(Ok(response))
    }

    fn late_cancellation_output(
        &mut self,
        delivery: OrderCollector<'_>,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
    ) -> (Vec<RuntimeMessage>, Vec<String>, Vec<TraceEvent>) {
        let (mut messages, prints, trace) = match result {
            Ok(response) => (response.messages, response.prints, response.trace),
            Err(failure) => (failure.messages, failure.prints, failure.trace),
        };
        append_cancel_message(&mut messages, delivery);
        self.last_message_list = messages.clone();
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::LastMessageList,
        );
        (messages, prints, trace)
    }

    fn force_cancelled_eval_result(
        &mut self,
        delivery: OrderCollector<'_>,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let (messages, prints, trace) = self.late_cancellation_output(delivery, result);

        Ok(SessionEvalResponse {
            value: Expr::call(
                system_expr("TerminatedEvaluation"),
                vec![Expr::string(EvalTerminationReason::Cancelled.tag())],
            ),
            termination: Some(EvalTerminationReason::Cancelled),
            messages,
            prints,
            trace,
        })
    }

    fn force_cancelled_file_result(
        &mut self,
        delivery: OrderCollector<'_>,
        result: Result<SessionEvalResponse, SessionRequestFailure>,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        let (messages, prints, trace) = self.late_cancellation_output(delivery, result);

        Err(SessionRequestFailure {
            error: SessionRequestError::Cancelled,
            messages,
            prints,
            trace,
        })
    }

    fn finish_cancelled_eval_response(
        &mut self,
        mut delivery: OrderCollector<'_>,
        checkpoint: RequestCheckpoint,
        mut reported: ReportedOutput,
        include_notice: bool,
    ) -> SessionEvalResponse {
        let before = self.messages.len();
        let (value, termination) = self
            .finalize_top_level_eval_value(Err(EvalError::Cancelled), checkpoint.mark)
            .expect("host cancellation is a terminated-evaluation value");
        let appended = self.messages.len() > before;
        if let Some(order) = delivery.as_deref_mut() {
            order.implicit_cancel = appended;
        }
        self.publish_reported_now(delivery, &mut reported);
        if appended && !include_notice {
            reported.messages.pop();
        }
        self.release_request_session_output(checkpoint.mark);

        SessionEvalResponse {
            value,
            termination,
            messages: reported.messages,
            prints: reported.prints,
            trace: reported.trace,
        }
    }
}

fn append_cancel_message(messages: &mut Vec<RuntimeMessage>, delivery: OrderCollector<'_>) {
    if messages
        .iter()
        .any(|message| message.symbol == "General" && message.tag == "cancel")
    {
        return;
    }

    if let Some(order) = delivery {
        order.committed.push(Occurrence::message(messages.len()));
        order.implicit_cancel = true;
    }
    messages.push(
        Session::runtime_message_for_non_loader_eval_error(&EvalError::Cancelled)
            .expect("host cancellation has a runtime message"),
    );
}

#[cfg(test)]
#[test]
fn ordered_late_cancel_tags_only_the_appended_notice() {
    for file in [false, true] {
        for guest in [false, true] {
            let mut s = Session::empty();
            let mut order = StreamOrder::default();
            let mut messages = Vec::new();
            if guest {
                messages.push(
                    Session::runtime_message_for_non_loader_eval_error(&EvalError::Cancelled)
                        .unwrap(),
                );
                order.committed.push(Occurrence::message(0));
            }
            order.committed.push(Occurrence::print(0));
            let result = Err(SessionRequestFailure {
                error: SessionRequestError::Exit { code: 7 },
                messages,
                prints: vec!["x".into()],
                trace: vec![],
            });
            let terminal = if file {
                s.force_cancelled_file_result(Some(&mut order), result)
            } else {
                s.force_cancelled_eval_result(Some(&mut order), result)
            };
            assert_eq!(terminal.is_err(), file);
            let view = order.finish(terminal);
            assert_eq!(view.event_count(), 2);
            assert_eq!(view.has_implicit_cancel(), !guest);
            assert_eq!(view.outcome().output_channels().1.len(), 1);
            let visible = view.omit_implicit_cancel();
            assert_eq!(visible.event_count(), 1 + usize::from(guest));
            assert_eq!(visible.events().next_back(), Some(OutputEvent::Print("x")));
            if guest {
                assert!(
                    matches!(visible.event(0), Some(OutputEvent::Message(m)) if m.tag == "cancel")
                );
            }
        }
    }
}
