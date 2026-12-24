//! The optional order is an invocation-local output of the ordinary driver.
//! Only a suspended report can carry it between invocations.
use super::*;

type Evaluation = Result<SessionEvalResponse, SessionRequestFailure>;

fn conflict(message: &str) -> SessionRequestFailure {
    SessionRequestFailure {
        error: SessionRequestError::Other {
            message: message.into(),
        },
        messages: Vec::new(),
        prints: Vec::new(),
        trace: Vec::new(),
    }
}

impl Session {
    pub(super) fn check_pending_output_mode(
        &self,
        ordered: bool,
    ) -> Result<(), SessionRequestFailure> {
        if !ordered && self.ordered_writer.is_some() {
            return Err(conflict("an ordered writer requires an ordered request"));
        }
        if self
            .pending_request
            .as_ref()
            .is_some_and(|pending| pending.order().is_some() != ordered)
        {
            return Err(conflict(
                "cannot change output mode while a request is pending",
            ));
        }
        Ok(())
    }

    /// Checks ordered delivery before installing an acceptance or a deadline.
    /// A legacy sink, or a pending legacy request, conflicts without changing
    /// session state. A cancelled wait still belongs to its original mode.
    pub fn check_ordered_request(&self) -> Result<(), SessionRequestFailure> {
        if self.print_sink.is_some() && self.ordered_writer.is_none() {
            return Err(conflict(
                "ordered output is incompatible with an installed print sink",
            ));
        }
        self.check_pending_output_mode(true)
    }

    fn ordered<T>(
        &mut self,
        external_sink: bool,
        run: impl FnOnce(&mut Session, OrderCollector<'_>) -> Result<T, SessionRequestFailure>,
    ) -> Ordered<Result<T, SessionRequestFailure>> {
        let admissible = if external_sink {
            self.check_pending_output_mode(true)
        } else {
            self.check_ordered_request()
        };
        if let Err(failure) = admissible {
            return Ordered::unpublished(Err(failure));
        }
        let mut order = StreamOrder::default();
        let outcome = run(self, Some(&mut order));
        order.finish(outcome)
    }

    /// Evaluates source with cumulative ordered output. Use ordered methods
    /// through completion, including cancellation retirement. The ordinary
    /// arrays and trace keep their independent publication rules. See
    /// [`Self::check_ordered_request`] for admission conflicts.
    pub fn eval_ordered_request(&mut self, input: &str) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.eval_request_admitted(order, input, None)
        })
    }

    /// Ordered counterpart of [`Self::eval_expr_request`].
    pub fn eval_expr_ordered_request(&mut self, expr: Expr) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.eval_expr_request_admitted(order, expr, None)
        })
    }

    /// Ordered script evaluation. Like ordinary batches, a wait is retireable
    /// by cancellation but cannot be resumed.
    pub fn eval_script_ordered_request(&mut self, source: &str) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.eval_script_request_admitted(order, source, None)
        })
    }

    /// Ordered file evaluation with the usual transaction and batch semantics.
    pub fn eval_file_ordered_request(&mut self, path: impl AsRef<Path>) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.eval_file_request_admitted(order, path.as_ref(), None)
        })
    }

    /// Answers an input wait obtained from an ordered value request.
    pub fn resume_eval_ordered_request_with_input(
        &mut self,
        input: impl Into<String>,
    ) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.resume_eval_request_with_input_mode(order, input)
        })
    }

    /// Continues an ordered debugger pause, optionally granting one instruction.
    pub fn resume_paused_vm_ordered_request(&mut self, single_step: bool) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            s.resume_paused_vm_request_mode(order, single_step)
        })
    }

    fn accepted_ordered(
        &mut self,
        accepted: AcceptedRequest,
        run: impl FnOnce(&mut Session, OrderCollector<'_>, Option<NonZeroU64>) -> Evaluation,
    ) -> Ordered<Evaluation> {
        self.ordered(false, |s, order| {
            let installed = Some(accepted.generation());
            s.install_accepted_request(accepted)?;
            run(s, order, installed)
        })
    }

    /// Ordered source under an existing acceptance. Check the mode before
    /// minting a ticket if a conflicting sink might be installed.
    pub fn eval_accepted_ordered_request(
        &mut self,
        accepted: AcceptedRequest,
        input: &str,
    ) -> Ordered<Evaluation> {
        self.accepted_ordered(accepted, |s, order, installed| {
            s.eval_request_admitted(order, input, installed)
        })
    }

    /// Ordered expression under an existing acceptance.
    pub fn eval_accepted_expr_ordered_request(
        &mut self,
        accepted: AcceptedRequest,
        expr: Expr,
    ) -> Ordered<Evaluation> {
        self.accepted_ordered(accepted, |s, order, installed| {
            s.eval_expr_request_admitted(order, expr, installed)
        })
    }

    /// Ordered script under an existing acceptance.
    pub fn eval_accepted_script_ordered_request(
        &mut self,
        accepted: AcceptedRequest,
        source: &str,
    ) -> Ordered<Evaluation> {
        self.accepted_ordered(accepted, |s, order, installed| {
            s.eval_script_request_admitted(order, source, installed)
        })
    }

    /// Ordered file under an existing acceptance.
    pub fn eval_accepted_file_ordered_request(
        &mut self,
        accepted: AcceptedRequest,
        path: impl AsRef<Path>,
    ) -> Ordered<Evaluation> {
        self.accepted_ordered(accepted, |s, order, installed| {
            s.eval_file_request_admitted(order, path.as_ref(), installed)
        })
    }

    /// Typed calls retire cancelled waits before converting arguments.
    #[doc(hidden)]
    pub fn finish_cancelled_pending_ordered_request(&mut self) -> Option<Ordered<Evaluation>> {
        let mut order = StreamOrder::default();
        let result = match self
            .check_ordered_request()
            .and_then(|_| self.retire_cancelled(Some(&mut order)))
        {
            Ok(None) => return None,
            Ok(Some(done)) => Ok(done),
            Err(error) => Err(error),
        };
        Some(order.finish(result))
    }

    /// An embedding adapter with an explicitly external, immediate print
    /// destination orders only the remaining buffered channels.
    #[doc(hidden)]
    pub fn eval_adapter_request(&mut self, input: &str) -> Ordered<Evaluation> {
        self.ordered(true, |s, order| s.eval_request_admitted(order, input, None))
    }

    #[doc(hidden)]
    pub fn resume_adapter_request(&mut self, input: impl Into<String>) -> Ordered<Evaluation> {
        self.ordered(true, |s, order| {
            s.resume_eval_request_with_input_mode(order, input)
        })
    }
}
