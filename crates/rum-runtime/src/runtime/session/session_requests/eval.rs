use super::*;

impl Session {
    pub fn eval_request(
        &mut self,
        input: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_request_admitted(None, input, None)
    }

    pub(super) fn eval_request_admitted(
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
        self.request_admitted = true;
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

    pub(super) fn eval_expr_request_admitted(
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
        self.request_admitted = true;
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
}
