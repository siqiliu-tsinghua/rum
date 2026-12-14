use super::super::*;

mod default_values;
mod down_values;
mod fast_match;
mod replace_all;

pub(in crate::runtime) use replace_all::ReplaceAllTraversalOutcome;
mod rhs;
mod sub_values;
mod up_values;

pub(in crate::runtime) use replace_all::RewriteRulePlan;

impl Session {
    pub(in crate::runtime) fn push_trace(&mut self, event: TraceEvent) {
        let depth = self.rule_trace_depth();
        self.push_trace_with_depth(event, depth);
    }

    pub(in crate::runtime) fn push_trace_transition(&mut self, event: TraceEvent) {
        let depth = self.evaluation_stack.len();
        self.push_trace_with_depth(event, depth);
    }

    pub(in crate::runtime) fn push_definition_stored_trace<F>(
        &mut self,
        symbol: &Symbol,
        kind: DefinitionKind,
        value: F,
    ) where
        F: FnOnce() -> Expr,
    {
        if !self.tracing_enabled
            && (self.monitor_scopes.is_empty() || !self.monitor_callbacks_enabled)
        {
            return;
        }

        self.refresh_definition_memory();

        let event = TraceEvent::DefinitionStored {
            symbol: symbol.to_string(),
            kind,
            value: value(),
        };

        self.push_trace(event);
    }

    pub(in crate::runtime) fn push_rule_applied_trace(
        &mut self,
        source: RuleApplicationSource,
        input: &Expr,
        rule: &Expr,
        result: &Expr,
    ) {
        if !self.tracing_enabled
            && (self.monitor_scopes.is_empty() || !self.monitor_callbacks_enabled)
        {
            return;
        }

        let event = TraceEvent::RuleApplied {
            source,
            input: input.clone(),
            rule: rule.clone(),
            result: result.clone(),
        };

        self.push_trace(event);
    }

    #[inline]
    pub(in crate::runtime) fn push_evaluation_pass_trace(&mut self, before: &Expr, after: &Expr) {
        if !self.tracing_enabled
            && (self.monitor_scopes.is_empty() || !self.monitor_callbacks_enabled)
        {
            return;
        }

        self.push_evaluation_pass_trace_slow(before, after);
    }

    #[cold]
    #[inline(never)]
    fn push_evaluation_pass_trace_slow(&mut self, before: &Expr, after: &Expr) {
        let event = TraceEvent::EvaluationPass {
            before: before.clone(),
            after: after.clone(),
        };

        self.push_trace_transition(event);
    }

    fn push_trace_with_depth(&mut self, event: TraceEvent, depth: usize) {
        if self.tracing_enabled {
            self.push_accounted_trace_events(event.clone(), depth);
        }

        if self.schedule_vm_monitor_event(&event) {
            return;
        }
        self.handle_monitor_trace_event(&event);
    }
}

fn runtime_profile_outcome_for_expr_result(
    result: &Result<Expr, EvalError>,
) -> RuntimeProfileOutcome {
    runtime_profile_outcome_for_result(result)
}

fn runtime_profile_outcome_for_result<T>(result: &Result<T, EvalError>) -> RuntimeProfileOutcome {
    match result {
        Ok(_) => RuntimeProfileOutcome::Ok,
        Err(EvalError::Return { .. }) => RuntimeProfileOutcome::Return,
        Err(EvalError::Thrown { .. }) | Err(EvalError::ThrownBypassingCatch { .. }) => {
            RuntimeProfileOutcome::Throw
        }
        Err(EvalError::InputRequired { .. }) => RuntimeProfileOutcome::InputRequired,
        Err(_) => RuntimeProfileOutcome::Error,
    }
}

fn runtime_profile_outcome_for_optional_fast_match(
    outcome: &Option<CompiledMatchOutcome>,
) -> RuntimeProfileOutcome {
    if outcome.is_some() {
        RuntimeProfileOutcome::Some
    } else {
        RuntimeProfileOutcome::None
    }
}

fn default_value_lhs(target: Expr, position: Option<usize>) -> Expr {
    let mut args = vec![target];
    if let Some(position) = position {
        args.push(Expr::integer(BigInt::from(position)));
    }
    Expr::call(system_expr(heads::patterns::DEFAULT), args)
}

fn exact_down_value_rhs(down_values: &[DownValue], lhs: &Expr) -> Option<Expr> {
    down_values
        .iter()
        .find(|down_value| down_value.lhs == *lhs)
        .map(|down_value| down_value.rhs.clone())
}

// The same scan driver is entered both initially and by its own typed frame.
// Monomorphization keeps the initial Result/EvalError path unchanged; only a
// resumed instantiation can consume a token to install fresh state.
pub(in crate::runtime) trait DefinitionResumeRoute<F: crate::runtime::kernel_api::TypedFrame>:
    Sized
{
    type Error;
    fn failure(error: EvalError) -> Self::Error;
    fn suspend(
        self,
        session: &mut Session,
        witness: crate::runtime::kernel_api::SlotWitness<F::Input>,
        request: RuntimeInputRequest,
        fresh: F,
    ) -> Result<F::Output, Self::Error>;
}

impl<F: crate::runtime::kernel_api::TypedFrame> DefinitionResumeRoute<F> for () {
    type Error = EvalError;
    #[inline(always)]
    fn failure(error: EvalError) -> Self::Error {
        error
    }
    fn suspend(
        self,
        session: &mut Session,
        witness: crate::runtime::kernel_api::SlotWitness<F::Input>,
        request: RuntimeInputRequest,
        fresh: F,
    ) -> Result<F::Output, Self::Error> {
        witness.suspend(session, request, fresh)
    }
}

impl<F: crate::runtime::kernel_api::TypedFrame> DefinitionResumeRoute<F>
    for crate::runtime::kernel_api::ContinueToken<'_, F>
{
    type Error = crate::runtime::kernel_api::ResumeStop<F::Output>;
    #[inline(always)]
    fn failure(error: EvalError) -> Self::Error {
        crate::runtime::kernel_api::ResumeStop::failure(error)
    }
    fn suspend(
        self,
        session: &mut Session,
        witness: crate::runtime::kernel_api::SlotWitness<F::Input>,
        request: RuntimeInputRequest,
        fresh: F,
    ) -> Result<F::Output, Self::Error> {
        Err(self.suspend(session, witness, request, fresh))
    }
}

/// A resumed pass can close a level whose root a wait kept live; `depth` is
/// then the caller prefix the closing instruction's mark recorded. Only the
/// suspended VM keeps levels across a wait. Kept out of the main impl so the
/// default build's locations and identity bytes stay unchanged.
#[cfg(any(test, feature = "suspension-vm"))]
impl Session {
    #[inline]
    pub(in crate::runtime) fn push_evaluation_pass_trace_at(
        &mut self,
        before: &Expr,
        after: &Expr,
        depth: usize,
    ) {
        if !self.tracing_enabled
            && (self.monitor_scopes.is_empty() || !self.monitor_callbacks_enabled)
        {
            return;
        }

        self.push_evaluation_pass_trace_at_slow(before, after, depth);
    }

    #[cold]
    #[inline(never)]
    fn push_evaluation_pass_trace_at_slow(&mut self, before: &Expr, after: &Expr, depth: usize) {
        let event = TraceEvent::EvaluationPass {
            before: before.clone(),
            after: after.clone(),
        };

        self.push_trace_with_depth(event, depth);
    }
}

impl Session {
    #[inline(always)]
    fn rule_trace_depth(&self) -> usize {
        let depth = self.evaluation_stack.len().saturating_sub(2);
        #[cfg(any(test, feature = "suspension-vm"))]
        let depth = self.vm_rule_trace_depth(depth);
        depth
    }
}
