use super::*;

impl Session {
    pub fn eval_script_request(
        &mut self,
        source: &str,
    ) -> Result<SessionEvalResponse, SessionRequestFailure> {
        self.eval_script_request_admitted(None, source, None)
    }

    pub(super) fn eval_script_request_admitted(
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
        self.request_admitted = true;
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

    pub(super) fn eval_file_request_admitted(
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
        self.request_admitted = true;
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
}
