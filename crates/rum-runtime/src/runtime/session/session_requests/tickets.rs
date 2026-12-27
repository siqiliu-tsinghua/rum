use super::*;

/// The ticket identity of a driver admission: the ticket this admission
/// installed or promoted for itself, or no ticket at all. An inherited or
/// foreign active ticket contributes nothing - that admission is plain, and
/// its report retires with no ticket finish.
pub(super) fn admission_owner(
    installed: Option<NonZeroU64>,
    promoted: Option<NonZeroU64>,
) -> ReportOwner {
    match installed.or(promoted) {
        Some(generation) => ReportOwner::ticketed(generation),
        None => ReportOwner::plain(),
    }
}

impl Session {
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

    /// One terminal packaging boundary for evaluation, batch, restore and
    /// cancellation outcomes. Admission rejections never reach this boundary:
    /// they must leave the unrelated, already pending request installed.
    #[inline]
    pub(in super::super) fn package_eval_request_outcome(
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
