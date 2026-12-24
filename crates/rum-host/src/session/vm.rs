//! Value requests pinned to the VM.
use super::*;
use crate::{HostMessage, HostStructuredOutput, HostTraceEvent};
use rum_runtime::{
    Ordered, OutputChannels, SessionEvalResponse, SessionRequestError, SessionRequestFailure,
    VmPauseHandle,
};

/// An instruction pause or the usual value, input, or failure response.
#[derive(Debug, PartialEq, Eq)]
pub enum HostVmOutcome {
    /// Execution stopped before an instruction at the host's request.
    Paused {
        /// Messages published through this instruction boundary.
        messages: Vec<HostMessage>,
        /// Printed output published through this boundary.
        prints: Vec<String>,
        /// Evaluation trace prefix.
        trace: Vec<HostTraceEvent>,
        /// The adapter-facing view of these outputs.
        outputs: Vec<HostStructuredOutput>,
    },
    /// The usual host outcome, including guest requests for a line of input.
    Evaluation(HostEvalOutcome),
}

/// Host access to the VM's value-request and stepping protocol.
pub struct HostVmSession {
    host: HostSession,
    handle: Option<VmPauseHandle>,
}

impl HostSessionBuilder {
    /// Enables host stepping on the session returned by the installers.
    pub fn build_suspension_vm(self) -> HostVmSession {
        let host = self.build();
        let handle = host.session.vm_pause_handle();
        HostVmSession { host, handle }
    }
}

impl HostVmSession {
    /// A thread-safe, one-shot trigger independent of the guest capability policy.
    ///
    /// Each call returns the session's current trigger. A terminal cancellation
    /// or retirement of a request closes that request's debugger epoch and
    /// invalidates the clones handed out earlier, so an old clone can never
    /// pause a later request; obtain the handle again to debug the next
    /// request. A pinned VM session without its debugger channel returns a
    /// detached trigger whose signals reach no session.
    pub fn pause_handle(&self) -> VmPauseHandle {
        if self.handle.is_none() {
            return VmPauseHandle::default();
        }
        self.host.session.vm_pause_handle().unwrap_or_default()
    }

    /// Begins a VM value request.
    pub fn eval(&mut self, source: &str) -> HostVmOutcome {
        self.segment(|s| s.eval_request(source))
    }

    /// Begins a VM request with cumulative ordered prints and messages.
    pub fn eval_ordered(&mut self, source: &str) -> Ordered<HostVmOutcome> {
        self.ordered_segment(|s| s.eval_ordered_request(source))
    }

    /// Ordered evaluation with a deadline shared by all instruction and input pauses.
    pub fn eval_ordered_with_timeout(
        &mut self,
        source: &str,
        timeout: Duration,
    ) -> Ordered<HostVmOutcome> {
        if !self.host.poisoned && self.host.session.check_ordered_request().is_ok() {
            self.arm_timeout(timeout);
        }
        self.eval_ordered(source)
    }

    /// Grants one instruction to an ordered VM request.
    pub fn step_ordered(&mut self) -> Ordered<HostVmOutcome> {
        self.ordered_segment(|s| s.resume_paused_vm_ordered_request(true))
    }

    /// Continues an ordered VM request.
    pub fn resume_ordered(&mut self) -> Ordered<HostVmOutcome> {
        self.ordered_segment(|s| s.resume_paused_vm_ordered_request(false))
    }

    /// Answers guest input during ordered stepping.
    pub fn resume_ordered_with_input(&mut self, line: &str) -> Ordered<HostVmOutcome> {
        self.ordered_segment(|s| s.resume_eval_ordered_request_with_input(line))
    }

    /// Evaluates with an absolute deadline that also covers time spent paused.
    pub fn eval_with_timeout(&mut self, source: &str, timeout: Duration) -> HostVmOutcome {
        self.arm_timeout(timeout);
        self.eval(source)
    }

    fn arm_timeout(&mut self, timeout: Duration) {
        if self.handle.is_some()
            && !self.host.session.vm_paused()
            && self.host.session.pending_input_request().is_none()
            && !self.host.owns_eval_timeout
        {
            self.host.session.set_eval_timeout(Some(timeout));
            self.host.owns_eval_timeout = true;
        }
    }

    /// Reserves or adopts the current VM request's cancellation token.
    pub fn cancel_handle(&self) -> HostCancelHandle {
        self.host.cancel_handle()
    }

    /// Executes one VM instruction after a host pause.
    pub fn step(&mut self) -> HostVmOutcome {
        self.segment(|s| s.resume_paused_vm_request(true))
    }

    /// Continues a host pause until completion or the next suspension.
    pub fn resume(&mut self) -> HostVmOutcome {
        self.segment(|s| s.resume_paused_vm_request(false))
    }

    /// Answers a guest input request.
    pub fn resume_with_input(&mut self, line: &str) -> HostVmOutcome {
        self.segment(|s| s.resume_eval_request_with_input(line))
    }

    /// Queues a line for the next guest input request.
    pub fn queue_input_response(&mut self, line: &str) {
        self.host.queue_input_response(line);
    }

    fn segment(
        &mut self,
        run: impl FnOnce(&mut Session) -> Result<SessionEvalResponse, SessionRequestFailure>,
    ) -> HostVmOutcome {
        self.vm_guard(|s| vm_outcome(run(s)), std::convert::identity)
    }

    fn ordered_segment(
        &mut self,
        run: impl FnOnce(&mut Session) -> Ordered<Result<SessionEvalResponse, SessionRequestFailure>>,
    ) -> Ordered<HostVmOutcome> {
        self.vm_guard(|s| run(s).map_outcome(vm_outcome), Ordered::unpublished)
    }

    fn vm_guard<T>(
        &mut self,
        run: impl FnOnce(&mut Session) -> T,
        unpublished: impl Fn(HostVmOutcome) -> T,
    ) -> T {
        if self.handle.is_none() {
            return unpublished(HostVmOutcome::Evaluation(HostEvalOutcome::Failure(
                synthesized_host_failure(
                    HostFailureCode::Other,
                    "the pinned VM has no debugger handle",
                ),
            )));
        }
        if self.host.poisoned {
            return unpublished(HostVmOutcome::Evaluation(poisoned_eval_outcome()));
        }
        self.host.guard(
            |host| run(&mut host.session),
            |msg| unpublished(HostVmOutcome::Evaluation(panic_eval_outcome(msg))),
        )
    }
}

impl OutputChannels for HostVmOutcome {
    type Message = HostMessage;

    fn output_channels(&self) -> (&[String], &[HostMessage]) {
        match self {
            Self::Paused {
                prints, messages, ..
            } => (prints, messages),
            Self::Evaluation(outcome) => outcome.output_channels(),
        }
    }
}

fn vm_outcome(result: Result<SessionEvalResponse, SessionRequestFailure>) -> HostVmOutcome {
    match result {
        Ok(done) => {
            HostVmOutcome::Evaluation(HostEvalOutcome::Success(eval_success_from_runtime(done)))
        }
        Err(wait) if wait.error == SessionRequestError::Paused => {
            let prefix = host_failure_from_runtime(wait);
            HostVmOutcome::Paused {
                messages: prefix.messages,
                prints: prefix.prints,
                trace: prefix.trace,
                outputs: prefix.outputs,
            }
        }
        Err(other) => HostVmOutcome::Evaluation(eval_failure_from_runtime(other)),
    }
}

#[cfg(test)]
pub(crate) fn assert_missing_debugger_handle_fails_before_the_request() {
    // No production constructor can select an engine without a debugger.
    // Inject that missing channel directly to keep the fail-closed check.
    let mut broken = HostVmSession {
        host: HostSession::new(),
        handle: None,
    };
    broken.pause_handle().request_pause();
    assert!(matches!(broken.eval("ran=42"),
        HostVmOutcome::Evaluation(HostEvalOutcome::Failure(f))
        if f.code == HostFailureCode::Other && f.message.contains("pinned VM")));
    assert_eq!(
        broken
            .host
            .session
            .eval_request("ValueQ[ran]")
            .unwrap()
            .value
            .to_string(),
        "False"
    );
}
