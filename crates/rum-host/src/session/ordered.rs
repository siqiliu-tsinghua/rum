//! Host projection preserves the runtime's channel ordinals. In particular
//! converting the grouped legacy outputs cannot determine the stream order.
use super::*;
use crate::HostMessage;
use rum_runtime::{Ordered, OutputChannels, SessionEvalResponse, SessionRequestFailure};

type Evaluation = Result<SessionEvalResponse, SessionRequestFailure>;

impl OutputChannels for HostEvalOutcome {
    type Message = HostMessage;

    fn output_channels(&self) -> (&[String], &[HostMessage]) {
        match self {
            Self::Success(done) => (&done.prints, &done.messages),
            Self::InputRequired(wait) => (&wait.prints, &wait.messages),
            Self::Failure(error) => (&error.prints, &error.messages),
        }
    }
}

pub(super) fn host_outcome(value: Evaluation) -> HostEvalOutcome {
    match value {
        Ok(done) => HostEvalOutcome::Success(eval_success_from_runtime(done)),
        Err(error) => eval_failure_from_runtime(error),
    }
}

impl HostSession {
    /// Installs the exclusive CLI destination before admission. The adapter
    /// must render each committed suffix before resuming or retiring a wait.
    /// The active writer cannot be detached while its request is pending.
    #[doc(hidden)]
    pub fn set_ordered_print_sink(&mut self, sink: impl PrintSink + 'static, limit: usize) -> bool {
        !self.poisoned && self.session.set_ordered_print_sink(Box::new(sink), limit)
    }

    fn ordered_guard(
        &mut self,
        run: impl FnOnce(&mut Self) -> Ordered<HostEvalOutcome>,
    ) -> Ordered<HostEvalOutcome> {
        if self.poisoned {
            return Ordered::unpublished(poisoned_eval_outcome());
        }
        self.guard(run, |message| {
            Ordered::unpublished(panic_eval_outcome(message))
        })
    }

    /// Evaluates once and returns the usual outcome with its committed order.
    ///
    /// Keep a per-request event count and render [`Ordered::events_from`] on
    /// each response. An earlier provisional message can delay a later print
    /// across a prompt. The ordinary per-channel arrays can run ahead. Render
    /// trace separately and the final result or failure once. A legacy print
    /// sink or a change of mode during a wait gives [`HostFailureCode::Other`]
    /// without advancing or retiring the pending request. Use ordered methods
    /// for the entire request, including cancellation retirement.
    pub fn eval_ordered(
        &mut self,
        request: impl Into<HostEvalRequest>,
    ) -> Ordered<HostEvalOutcome> {
        self.ordered_source(request, None)
    }

    /// Ordered evaluation with one timeout budget across all input pauses.
    pub fn eval_ordered_with_timeout(
        &mut self,
        request: impl Into<HostEvalRequest>,
        timeout: Duration,
    ) -> Ordered<HostEvalOutcome> {
        self.ordered_source(request, Some(timeout))
    }

    fn ordered_source(
        &mut self,
        request: impl Into<HostEvalRequest>,
        timeout: Option<Duration>,
    ) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            // Even converting a host request can run consumer code.
            if let Err(failure) = host.session.check_ordered_request() {
                return Ordered::unpublished(eval_failure_from_runtime(failure));
            }
            if timeout.is_some()
                && host.session.pending_input_request().is_none()
                && !host.session.vm_paused()
            {
                host.session.set_eval_timeout(timeout);
                host.owns_eval_timeout = true;
            }
            host.session
                .eval_ordered_request(&request.into().source)
                .map_outcome(host_outcome)
        })
    }

    /// Calls a resolved head with the same typed data conversion as [`Self::call`].
    pub fn call_ordered(&mut self, head: &str, args: &[HostTyped]) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            if let Some(done) = host.session.finish_cancelled_pending_ordered_request() {
                return done.map_outcome(host_outcome);
            }
            if let Err(failure) = host.session.reject_overlapping_evaluation_request() {
                return Ordered::unpublished(eval_failure_from_runtime(failure));
            }
            match host.call_expression(head, args) {
                Ok(expr) => host
                    .session
                    .eval_expr_ordered_request(expr)
                    .map_outcome(host_outcome),
                Err(failure) => Ordered::unpublished(HostEvalOutcome::Failure(failure)),
            }
        })
    }

    /// Ordered script evaluation. Batch waits can be cancelled but cannot resume.
    pub fn eval_script_ordered(&mut self, source: &str) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            host.session
                .eval_script_ordered_request(source)
                .map_outcome(host_outcome)
        })
    }

    /// Ordered file evaluation with the same transaction as [`Self::eval_file`].
    pub fn eval_file_ordered(&mut self, path: impl AsRef<Path>) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            host.session
                .eval_file_ordered_request(path)
                .map_outcome(host_outcome)
        })
    }

    /// Resumes an ordered value request with a line of guest input.
    pub fn resume_ordered_with_input(
        &mut self,
        input: impl Into<String>,
    ) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            host.session
                .resume_eval_ordered_request_with_input(input)
                .map_outcome(host_outcome)
        })
    }

    /// Retires a cancelled legacy input wait for an adapter supplying its
    /// own terminal reason. Preserves guest messages identical to the notice.
    #[doc(hidden)]
    pub fn retire_unserviceable_input(&mut self) -> Option<HostEvalOutcome> {
        if self.poisoned {
            return Some(poisoned_eval_outcome());
        }
        self.guard(
            |host| {
                host.session
                    .retire_unserviceable_input_request()
                    .transpose()
                    .map(host_outcome)
            },
            |message| Some(panic_eval_outcome(message)),
        )
    }

    /// Adapters honor a caller-installed external sink. Such prints are
    /// immediate and exclusive, outside the ordered buffered channels.
    /// An adapter owning the session may retire its cancelled ordered wait.
    #[doc(hidden)]
    pub fn eval_for_adapter(&mut self, source: &str) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            host.session
                .eval_adapter_request(source)
                .map_outcome(host_outcome)
        })
    }

    /// Borrowing an existing session never authorizes adopting a caller's
    /// pending wait, even when its cancellation has already been requested.
    #[doc(hidden)]
    pub fn eval_for_borrowed_adapter(&mut self, source: &str) -> Ordered<HostEvalOutcome> {
        if !self.poisoned {
            if let Err(failure) = self.session.reject_overlapping_evaluation_request() {
                return Ordered::unpublished(eval_failure_from_runtime(failure));
            }
        }
        self.eval_for_adapter(source)
    }

    #[doc(hidden)]
    pub fn resume_for_adapter(&mut self, input: impl Into<String>) -> Ordered<HostEvalOutcome> {
        self.ordered_guard(|host| {
            host.session
                .resume_adapter_request(input)
                .map_outcome(host_outcome)
        })
    }
}
