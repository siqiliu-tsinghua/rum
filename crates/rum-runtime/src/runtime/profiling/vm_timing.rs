//! A legacy sample describes the initial physical invocation. Its logical
//! record can outlive it through any number of waits, even on other threads.
//! Keep the clocks out of the suspended machine.
use super::*;
use crate::runtime::{
    evaluation_cache_profile_source_timing_start, record_profile_definition_rhs_eval_by_source,
    record_profile_eval_module_by_source,
};
use logical::{AggregateKey, Outcome};

#[derive(Default)]
pub(in crate::runtime) struct Physical {
    runtime: Option<RuntimePathTimingToken>,
    builtin: Option<BuiltinTimingToken>,
    rule: Option<Instant>,
    source: Option<Instant>,
}

impl Physical {
    pub(in crate::runtime) fn start(key: AggregateKey) -> Self {
        let mut sample = Self::default();
        match key {
            AggregateKey::Runtime { phase, .. } => {
                sample.runtime = runtime_path_timing_start_slow(phase);
                match phase {
                    "definition.rhs.total" => {
                        sample.source = evaluation_cache_profile_source_timing_start(
                            "definition_rhs_eval_by_source",
                        );
                    }
                    "module.eval.total" => {
                        sample.source =
                            evaluation_cache_profile_source_timing_start("eval_module_by_source");
                    }
                    _ => {}
                }
            }
            AggregateKey::Builtin { symbol, arity, .. } => {
                sample.builtin = builtin_timing_start(&symbol, usize::from(arity));
            }
            AggregateKey::Definition { .. } => sample.rule = definition_rule_timing_start(),
            AggregateKey::RuleRhs { .. } => {}
        }
        sample
    }

    /// The synchronous finish decision samples the incoming carrier. Its
    /// caller publishes the translated disposition on the enclosing rule.
    pub(in crate::runtime) fn finish_rhs(
        error: Option<&crate::runtime::EvalError>,
        catches_return: bool,
    ) -> Option<&crate::runtime::EvalError> {
        use crate::runtime::EvalError;
        let clock = runtime_path_timing_start("definition.rhs.finish");
        let (outcome, result) = match error {
            None => (RuntimeProfileOutcome::Ok, None),
            Some(EvalError::Return { .. }) if catches_return => {
                (RuntimeProfileOutcome::Return, None)
            }
            Some(EvalError::Return { .. }) => (RuntimeProfileOutcome::Return, error),
            Some(EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. }) => {
                (RuntimeProfileOutcome::Throw, error)
            }
            Some(_) => (RuntimeProfileOutcome::Error, error),
        };
        record_profile_runtime_path_timing(clock, outcome);
        result
    }

    pub(in crate::runtime) fn finish(mut self, key: AggregateKey, outcome: Option<Outcome>) {
        use RuntimeProfileOutcome as Legacy;
        let legacy = match outcome {
            Some(Outcome::Ok) => Legacy::Ok,
            Some(Outcome::Some) => Legacy::Some,
            Some(Outcome::None) => Legacy::None,
            Some(Outcome::Error | Outcome::Cancelled) => Legacy::Error,
            Some(Outcome::Return) => Legacy::Return,
            Some(Outcome::Throw) => Legacy::Throw,
            None => Legacy::InputRequired,
        };
        let ok = matches!(legacy, Legacy::Ok | Legacy::Some | Legacy::None);
        if let Some(token) = self.runtime.take() {
            match token.key.phase {
                "definition.rhs.total" => {
                    record_profile_definition_rhs_eval(Some(token.start));
                    record_profile_definition_rhs_eval_by_source(self.source.take());
                }
                "module.eval.total" => {
                    record_profile_eval_module_by_source(self.source.take(), true)
                }
                _ => {}
            }
            record_profile_runtime_path_timing(Some(token), legacy);
        }
        if let AggregateKey::Definition {
            kind,
            symbol,
            index,
        } = key
        {
            record_profile_definition_rule_timing(kind, &symbol, index as usize, self.rule, ok);
        }
        record_profile_builtin_timing(self.builtin.take(), ok);
    }
}

// A superseded epoch must never write into the new one. Reset has already
// cleared its stacks. On panic unwind only our own outstanding TLS clocks.
impl Drop for Physical {
    fn drop(&mut self) {
        if let Some(token) = self.runtime.take() {
            RUNTIME_PATH_TIMING_STACK.with_borrow_mut(|stack| {
                if stack.last().is_some_and(|frame| frame.key == token.key) {
                    stack.pop();
                }
            });
        }
        if let Some(token) = self.builtin.take() {
            BUILTIN_TIMING_STACK.with_borrow_mut(|stack| {
                if stack.last().is_some_and(|frame| frame.key == token.key) {
                    stack.pop();
                }
            });
        }
        if self.source.is_some() {
            record_profile_eval_module_by_source(self.source.take(), true);
        }
    }
}
