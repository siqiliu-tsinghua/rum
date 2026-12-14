//! LP02 infrastructure and LP03 evaluator, dispatch and argument phase records.
use crate::runtime::{EvalError, Expr, suspension::Slot};
use std::sync::Arc;

mod budget;
mod collector;
#[cfg(test)]
pub(in crate::runtime) use collector::stash_boundary as brief713_probe_stash;
#[cfg(test)]
pub(in crate::runtime) fn brief713_probe_process_bytes() -> usize {
    budget::process_bytes()
}
mod context;
pub(in crate::runtime) mod epoch;
mod incoming;
pub(in crate::runtime) mod index;
pub(in crate::runtime) mod module;
pub(in crate::runtime) mod publication;
mod queue_api;
mod record;
pub(in crate::runtime) mod segments;
pub(in crate::runtime) mod source_stack;
pub(in crate::runtime) mod synchronous;
mod totals;

pub(in crate::runtime) use budget::Storage;
pub(in crate::runtime) use collector::take_evaluation_pass_boundary;
pub(in crate::runtime) use collector::{drain_attached, drain_attached_for, set_hooks_admitted};
pub(in crate::runtime) use context::{
    Context, ContextGuard, ExecutionScope, refresh_execution_control,
};
#[cfg(not(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
)))]
pub(in crate::runtime) use epoch::drop_session;
pub(in crate::runtime) use epoch::{Epoch, summary};
pub(in crate::runtime) use record::*;

#[cfg(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
))]
type BoundaryStorage = Option<Storage>;
#[cfg(not(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
)))]
type BoundaryStorage = Storage;

const _: () = assert!(std::mem::size_of::<BoundaryStorage>() == std::mem::size_of::<Storage>());

pub(in crate::runtime) struct ProfileBoundary {
    pub(in crate::runtime) epoch: Arc<Epoch>,
    pub(in crate::runtime) record: RecordId,
    pub(in crate::runtime) _storage: BoundaryStorage,
}

impl ProfileBoundary {
    pub(in crate::runtime) fn belongs_to(
        &self,
        control: &Arc<crate::runtime::RequestInterruptState>,
    ) -> bool {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return false;
        };
        self.belongs_to_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
            control,
        )
    }

    pub(in crate::runtime) fn belongs_to_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,

        control: &Arc<crate::runtime::RequestInterruptState>,
    ) -> bool {
        self.epoch
            .inspect_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                self.record,
            )
            .is_some_and(|(owner, _, _)| {
                Arc::ptr_eq(&owner.control, control)
                    && owner.generation == control.logical_generation()
            })
    }
    pub(in crate::runtime) fn complete(&self, outcome: Outcome) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.complete_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
            outcome,
        )
    }

    pub(in crate::runtime) fn complete_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
        outcome: Outcome,
    ) {
        segments::finish_active_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            &self.epoch,
            self.record,
        );
        self.epoch.close_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            self.record,
            Ok(outcome),
        );
    }
    pub(in crate::runtime) fn abandon(&self, reason: Retire) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let access = crate::runtime::profiling::lease::admit();
        self.abandon_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            access.as_ref(),
            reason,
        )
    }

    pub(in crate::runtime) fn abandon_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: Option<&crate::runtime::profiling::lease::Admitted>,
        reason: Retire,
    ) {
        segments::finish_active_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            &self.epoch,
            self.record,
        );
        self.epoch.close_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            _access,
            self.record,
            match reason {
                Retire::Structural(crate::runtime::suspension::AbandonReason::CancelledRequest) => {
                    Ok(Outcome::Cancelled)
                }
                _ => Err(reason),
            },
        );
    }
    pub(in crate::runtime) fn policy(&self) -> Option<Policy> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        let Some(access) = crate::runtime::profiling::lease::admit() else {
            return None;
        };
        self.policy_admitted(
            #[cfg(any(
                test,
                feature = "test-builtin-memory-growth",
                feature = "test-continuation-slots"
            ))]
            &access,
        )
    }

    pub(in crate::runtime) fn policy_admitted(
        &self,
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        _access: &crate::runtime::profiling::lease::Admitted,
    ) -> Option<Policy> {
        self.epoch
            .inspect_admitted(
                #[cfg(any(
                    test,
                    feature = "test-builtin-memory-growth",
                    feature = "test-continuation-slots"
                ))]
                _access,
                self.record,
            )
            .map(|(_, _, p)| p)
    }
}
#[cfg(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
))]
impl ProfileBoundary {
    pub(in crate::runtime) fn release_admitted(
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        access: &crate::runtime::profiling::lease::Admitted,
        boundary: Arc<Self>,
    ) {
        let Some(mut boundary) = Arc::into_inner(boundary) else {
            return;
        };
        let storage = boundary._storage.take();
        boundary.abandon_admitted(Some(access), Retire::LastDrop);
        drop(boundary);
        drop(storage);
    }
}

impl Drop for ProfileBoundary {
    fn drop(&mut self) {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        if self._storage.is_none() {
            return;
        }
        self.abandon(Retire::LastDrop);
    }
}

pub(in crate::runtime) struct Call {
    inner: Box<CallInner>,
}

struct CallInner {
    epoch: Arc<Epoch>,
    record: RecordId,
    segment: Option<segments::Segment>,
    finished: bool,
    _storage: Storage,
}

pub(in crate::runtime) struct DefinitionRuleTimingToken(Box<DefinitionRuleRecord>);

pub(in crate::runtime) struct DefinitionRuleRecord {
    start: Option<std::time::Instant>,
    call: Option<Call>,
    _storage: Option<Storage>,
}

const _: () = assert!(
    std::mem::size_of::<Option<DefinitionRuleTimingToken>>() == std::mem::size_of::<Option<Call>>()
);

#[derive(Clone)]
pub(in crate::runtime) struct Frontier {
    pub(in crate::runtime) generation: crate::runtime::suspension::SuspensionGeneration,
    pub(in crate::runtime) after: Option<crate::runtime::suspension::CellId>,
    pub(in crate::runtime) control: Arc<crate::runtime::RequestInterruptState>,
    pub(in crate::runtime) request_generation: u64,
}

pub(in crate::runtime) fn error_outcome(error: &crate::runtime::EvalError) -> Outcome {
    use crate::runtime::EvalError;
    match error {
        EvalError::Return { .. } => Outcome::Return,
        EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. } => Outcome::Throw,
        EvalError::Cancelled => Outcome::Cancelled,
        _ => Outcome::Error,
    }
}

impl crate::runtime::Session {
    #[inline]
    pub(in crate::runtime) fn logical_phase_start(
        &self,
        phase: &'static str,
        policy: Policy,
    ) -> Option<Call> {
        if !crate::runtime::profiling::lexical_profile_enabled() {
            return None;
        }
        Self::logical_phase_start_slow(self, phase, policy)
    }

    #[cold]
    #[inline(never)]
    fn logical_phase_start_slow(&self, phase: &'static str, policy: Policy) -> Option<Call> {
        Call::start(
            self,
            AggregateKey::Runtime {
                phase,
                source: crate::runtime::evaluation_profile_current_source_symbol(),
            },
            policy,
        )
    }

    #[inline]
    pub(in crate::runtime) fn definition_rule_timing_start_adopted(
        &self,
        kind: &'static str,
        symbol: &crate::runtime::Symbol,
        index: usize,
    ) -> Option<DefinitionRuleTimingToken> {
        if !crate::runtime::profiling::lexical_profile_enabled() {
            return None;
        }
        Self::definition_rule_timing_start_adopted_slow(self, kind, symbol, index)
    }

    #[cold]
    #[inline(never)]
    fn definition_rule_timing_start_adopted_slow(
        &self,
        kind: &'static str,
        symbol: &crate::runtime::Symbol,
        index: usize,
    ) -> Option<DefinitionRuleTimingToken> {
        let start = super::definition_rule_timing_start();
        let (call, storage) =
            match Self::logical_definition_rule_start_slow(self, kind, symbol.clone(), index) {
                Some(call) => match call
                    .inner
                    .epoch
                    .storage(std::mem::size_of::<DefinitionRuleRecord>() + 16)
                {
                    Some(storage) => (Some(call), Some(storage)),
                    None => (None, None),
                },
                None => (None, None),
            };
        if start.is_none() && call.is_none() {
            return None;
        }
        Some(DefinitionRuleTimingToken(Box::new(DefinitionRuleRecord {
            start,
            call,
            _storage: storage,
        })))
    }

    #[cold]
    #[inline(never)]
    fn logical_definition_rule_start_slow(
        &self,
        kind: &'static str,
        symbol: crate::runtime::Symbol,
        index: usize,
    ) -> Option<Call> {
        let index = u32::try_from(index).ok()?;
        Call::start(
            self,
            AggregateKey::Definition {
                kind,
                symbol,
                index,
            },
            Policy::OptionalExpr,
        )
    }
}

#[inline]
pub(in crate::runtime) fn record_profile_definition_rule_timing_adopted(
    kind: &'static str,
    symbol: &crate::runtime::Symbol,
    index: usize,
    token: Option<DefinitionRuleTimingToken>,
    result_is_ok: bool,
    result: &Result<Option<Expr>, EvalError>,
) {
    if let Some(token) = token {
        record_profile_definition_rule_timing_adopted_slow(
            kind,
            symbol,
            index,
            token,
            result_is_ok,
            result,
        );
    }
}

#[cold]
#[inline(never)]
fn record_profile_definition_rule_timing_adopted_slow(
    kind: &'static str,
    symbol: &crate::runtime::Symbol,
    index: usize,
    token: DefinitionRuleTimingToken,
    result_is_ok: bool,
    result: &Result<Option<Expr>, EvalError>,
) {
    let DefinitionRuleRecord {
        start,
        call,
        _storage,
    } = *token.0;
    super::record_profile_definition_rule_timing(kind, symbol, index, start, result_is_ok);
    complete_definition_rule(call, result);
}

pub(in crate::runtime) fn finish_logical_expr(
    call: Option<Call>,
    result: &Result<Expr, EvalError>,
) {
    finish_logical_total(call, result);
}

/// `rhs-total` in both overloads: a successful application total is `Ok`,
/// never `Some`, whatever the overload's carrier is.
pub(in crate::runtime) fn finish_logical_total<T>(
    call: Option<Call>,
    result: &Result<T, crate::runtime::EvalError>,
) {
    if let Some(call) = call {
        call.finish(match result {
            Ok(_) => Outcome::Ok,
            Err(error) => error_outcome(error),
        });
    }
}

pub(in crate::runtime) fn finish_logical_optional(
    call: Option<Call>,
    result: &Result<Option<Expr>, EvalError>,
) {
    if let Some(call) = call {
        call.finish(match result {
            Ok(Some(_)) => Outcome::Some,
            Ok(None) => Outcome::None,
            Err(error) => error_outcome(error),
        });
    }
}

pub(in crate::runtime) fn finish_logical_optional_none(call: Option<Call>) {
    if let Some(call) = call {
        call.finish(Outcome::None);
    }
}

/// Completes the rule record with the application overload's actual result.
/// `Err(InputRequired)` marks the pause and closes the record locally.
pub(in crate::runtime) fn complete_definition_rule(
    call: Option<Call>,
    result: &Result<Option<Expr>, crate::runtime::EvalError>,
) {
    let Some(call) = call else {
        return;
    };
    match result {
        Err(crate::runtime::EvalError::InputRequired { .. }) => call.defer_definition(),
        other => finish_logical_optional(Some(call), other),
    }
}

pub(in crate::runtime) fn finish_logical_expr_ok(call: Option<Call>) {
    if let Some(call) = call {
        call.finish(Outcome::Ok);
    }
}

pub(in crate::runtime) fn finish_logical_error(call: Option<Call>, error: &EvalError) {
    if let Some(call) = call {
        call.finish(error_outcome(error));
    }
}

pub(in crate::runtime) fn finish_logical_prepared(
    call: Option<Call>,
    result: &Result<crate::runtime::eval_call_prepare::PreparedCallArguments, EvalError>,
) {
    if let Some(call) = call {
        call.finish(match result {
            Ok(_) => Outcome::Ok,
            Err(error) => error_outcome(error),
        });
    }
}

fn phase_timing_outcome<T>(result: &Result<T, EvalError>) -> super::RuntimeProfileOutcome {
    match result {
        Ok(_) => super::RuntimeProfileOutcome::Ok,
        Err(EvalError::Return { .. }) => super::RuntimeProfileOutcome::Return,
        Err(EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. }) => {
            super::RuntimeProfileOutcome::Throw
        }
        Err(EvalError::InputRequired { .. }) => super::RuntimeProfileOutcome::InputRequired,
        Err(_) => super::RuntimeProfileOutcome::Error,
    }
}

pub(in crate::runtime) trait PhaseCompletion {
    fn timing_outcome(result: &Result<Self, EvalError>) -> super::RuntimeProfileOutcome
    where
        Self: Sized;

    fn finish_logical(call: Option<Call>, result: &Result<Self, EvalError>)
    where
        Self: Sized;
}

impl PhaseCompletion for Expr {
    fn timing_outcome(result: &Result<Self, EvalError>) -> super::RuntimeProfileOutcome {
        phase_timing_outcome(result)
    }

    fn finish_logical(call: Option<Call>, result: &Result<Self, EvalError>) {
        finish_logical_expr(call, result);
    }
}

impl PhaseCompletion for Option<Expr> {
    fn timing_outcome(result: &Result<Self, EvalError>) -> super::RuntimeProfileOutcome {
        match result {
            Ok(Some(_)) => super::RuntimeProfileOutcome::Some,
            Ok(None) => super::RuntimeProfileOutcome::None,
            Err(_) => phase_timing_outcome(result),
        }
    }

    fn finish_logical(call: Option<Call>, result: &Result<Self, EvalError>) {
        finish_logical_optional(call, result);
    }
}

impl PhaseCompletion for crate::runtime::eval_call_prepare::PreparedCallArguments {
    fn timing_outcome(result: &Result<Self, EvalError>) -> super::RuntimeProfileOutcome {
        phase_timing_outcome(result)
    }

    fn finish_logical(call: Option<Call>, result: &Result<Self, EvalError>) {
        finish_logical_prepared(call, result);
    }
}

/// The matcher routes' carrier: a match and a miss both complete the call.
impl PhaseCompletion for crate::runtime::pattern_matching::CompiledMatchOutcome {
    fn timing_outcome(
        result: &Result<Self, crate::runtime::EvalError>,
    ) -> super::RuntimeProfileOutcome {
        phase_timing_outcome(result)
    }

    fn finish_logical(call: Option<Call>, result: &Result<Self, crate::runtime::EvalError>) {
        if let Some(call) = call {
            call.finish(match result {
                Ok(_) => Outcome::Ok,
                Err(error) => error_outcome(error),
            });
        }
    }
}

#[cfg(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
))]
pub struct LogicalProfileTestLease {
    inner: super::lease::TestLease,
}

#[cfg(any(
    test,
    feature = "test-builtin-memory-growth",
    feature = "test-continuation-slots"
))]
impl crate::runtime::Session {
    #[doc(hidden)]
    pub fn logical_profile_test_acquire() -> LogicalProfileTestLease {
        LogicalProfileTestLease {
            inner: super::lease::lease(),
        }
    }
    /// Isolated native test span; no production phase uses the LP02 engine.
    #[doc(hidden)]
    pub fn logical_profile_test_span(
        &mut self,
        phase: &'static str,
        expr: crate::runtime::Expr,
    ) -> Result<crate::runtime::Expr, crate::runtime::EvalError> {
        if !super::lexical_profile_enabled() {
            return self.evaluate(expr);
        }
        let call = Call::start(
            self,
            AggregateKey::Runtime {
                phase,
                source: crate::runtime::evaluation_profile_current_source_symbol(),
            },
            Policy::Expr,
        );
        let outcome = self.evaluate(expr);
        if let Some(call) = call {
            match &outcome {
                Err(crate::runtime::EvalError::InputRequired { .. }) => {
                    if let Some(boundary) = call.pause() {
                        self.logical_insert_boundary(boundary, None, false);
                    }
                }
                Ok(_) => call.finish(Outcome::Ok),
                Err(error) => call.finish(error_outcome(error)),
            }
        }
        outcome
    }

    #[doc(hidden)]
    pub fn logical_profile_test_source_scope(
        &mut self,
        source: crate::runtime::Symbol,
        expr: crate::runtime::Expr,
    ) -> Result<crate::runtime::Expr, crate::runtime::EvalError> {
        let _guard = crate::runtime::evaluation_profile_definition_source(source);
        self.evaluate(expr)
    }

    #[doc(hidden)]
    pub fn logical_profile_test_rows() -> Vec<(String, [u64; 10])> {
        epoch::current()
            .map(|e| {
                e.rows()
                    .into_iter()
                    .map(|(key, c)| {
                        (
                            format!("{key:?}"),
                            [
                                c.calls,
                                c.ok,
                                c.err,
                                c.some,
                                c.none,
                                c.return_err,
                                c.throw_err,
                                c.cancelled,
                                c.abandoned,
                                c.open,
                            ],
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[doc(hidden)]
    pub fn logical_profile_test_leases() -> usize {
        epoch::current()
            .map(|e| e.contexts.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(0)
    }

    #[doc(hidden)]
    pub fn logical_profile_test_assert_quiescent() {
        if let Some(epoch) = epoch::current() {
            epoch.assert_quiescent();
        }
    }

    #[doc(hidden)]
    pub fn logical_profile_test_reset(lease: &LogicalProfileTestLease) {
        epoch::reset_for_lease(&lease.inner);
    }

    #[doc(hidden)]
    pub fn logical_profile_test_reasons() -> [u64; 11] {
        let mut reasons = [0; 11];
        if let Some(epoch) = epoch::current() {
            for (_, counts) in epoch.rows() {
                for (target, value) in reasons.iter_mut().zip(counts.abandonment_reasons) {
                    *target += value;
                }
            }
        }
        reasons
    }

    #[doc(hidden)]
    pub fn logical_profile_test_pauses() -> u64 {
        epoch::current()
            .map(|e| {
                e.rows()
                    .iter()
                    .map(|(_, c)| c.pauses + c.input_required)
                    .sum()
            })
            .unwrap_or(0)
    }

    #[doc(hidden)]
    pub fn logical_profile_test_reasons_for(phase: &'static str) -> [u64; 11] {
        let mut reasons = [0; 11];
        if let Some(epoch) = epoch::current() {
            for (key, counts) in epoch.rows() {
                if matches!(key, AggregateKey::Runtime { phase: actual, .. } if actual == phase) {
                    for (target, value) in reasons.iter_mut().zip(counts.abandonment_reasons) {
                        *target += value;
                    }
                }
            }
        }
        reasons
    }

    #[doc(hidden)]
    pub fn logical_profile_test_pauses_for(phase: &'static str) -> u64 {
        epoch::current()
            .map(|e| {
                e.rows()
                    .iter()
                    .filter(|(key, _)| {
                        matches!(key, AggregateKey::Runtime { phase: actual, .. } if *actual == phase)
                    })
                    .map(|(_, c)| c.pauses)
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Physical `InputRequired` observations for the `Runtime` phase or
    /// `Definition` kind named `name`. A retained definition call closes `ok`
    /// at its consumer, so this is where its pause is recorded.
    #[doc(hidden)]
    pub fn logical_profile_test_input_required_for(name: &'static str) -> u64 {
        epoch::current()
            .map(|e| {
                e.rows()
                    .iter()
                    .filter(|(key, _)| match key {
                        AggregateKey::Runtime { phase, .. } => *phase == name,
                        AggregateKey::Definition { kind, .. } => *kind == name,
                        _ => false,
                    })
                    .map(|(_, c)| c.input_required)
                    .sum()
            })
            .unwrap_or(0)
    }
}

impl Call {
    /// The caller invokes this only inside its existing enabled slow path.
    pub(in crate::runtime) fn start(
        session: &crate::runtime::Session,
        key: AggregateKey,
        policy: Policy,
    ) -> Option<Self> {
        #[cfg(any(
            test,
            feature = "test-builtin-memory-growth",
            feature = "test-continuation-slots"
        ))]
        if crate::runtime::profiling::lease::blocks_unregistered_thread() {
            return None;
        }
        let control = session.request_interrupt_control.borrow();
        let (epoch, owner, parent) = match segments::owner(&control) {
            Some((epoch, owner, parent)) => (epoch, owner, Some(parent)),
            None => (
                epoch::current()?,
                Owner {
                    control: Arc::clone(&control),
                    generation: control.logical_generation(),
                    root: epoch::next_id(),
                },
                None,
            ),
        };
        Self::start_owned(epoch, owner, parent, key, policy)
    }

    fn start_from_active(key: AggregateKey, policy: Policy) -> Option<Self> {
        // The free start differs from the sessionful start only in where the
        // control comes from: the TLS execution scope instead of the session.
        // The owner-or-root rule below is `Call::start`'s rule verbatim.
        let control = context::execution_control()?;
        if let Some((epoch, owner, parent)) = segments::owner(&control) {
            return Self::start_owned(epoch, owner, Some(parent), key, policy);
        }
        Self::start_owned(
            epoch::current()?,
            Owner {
                generation: control.logical_generation(),
                control,
                root: epoch::next_id(),
            },
            None,
            key,
            policy,
        )
    }

    fn start_owned(
        epoch: Arc<Epoch>,
        owner: Owner,
        parent: Option<RecordId>,
        key: AggregateKey,
        policy: Policy,
    ) -> Option<Self> {
        let record = epoch.open(owner, parent, key, policy)?;
        let segment = segments::enter(&epoch, record)?;
        let storage = epoch.storage(std::mem::size_of::<CallInner>() + 16)?;
        Some(Self {
            inner: Box::new(CallInner {
                epoch,
                record,
                segment: Some(segment),
                finished: false,
                _storage: storage,
            }),
        })
    }
    pub(in crate::runtime) fn finish(mut self, outcome: Outcome) {
        self.inner.segment.take();
        self.inner.epoch.close(self.inner.record, Ok(outcome));
        self.inner.finished = true;
    }
    fn finish_input_required(self) {
        self.inner.epoch.input_required(self.inner.record);
        self.finish(Outcome::Error);
    }
    pub(in crate::runtime) fn pause(self) -> Option<Arc<ProfileBoundary>> {
        if let Some(segment) = &self.inner.segment {
            segment.pause();
        }
        self.into_boundary()
    }
    fn retain(self) -> Option<Arc<ProfileBoundary>> {
        self.inner.epoch.observe_silent_retention(self.inner.record);
        self.into_boundary()
    }
    fn into_boundary(mut self) -> Option<Arc<ProfileBoundary>> {
        self.inner.segment.take();
        let storage = self
            .inner
            .epoch
            .storage(std::mem::size_of::<ProfileBoundary>() + 16)?;
        self.inner.finished = true;
        Some(Arc::new(ProfileBoundary {
            epoch: Arc::clone(&self.inner.epoch),
            record: self.inner.record,
            _storage: storage.into(),
        }))
    }
}

#[derive(Clone, Copy)]
pub(in crate::runtime) struct AdoptedSite {
    pub policy: Policy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum PhaseKey {
    EvaluateTotal,
    EvaluateOnceUnstable,
    EvaluateInnerUnstableTotal,
    EvaluateInnerUnstableSymbol,
    EvaluateInnerUnstableCall,
    EvaluateInnerUnstableAtom,
    EvaluateAtomFastPathTotal,
    EvaluateAtomFastPathStableSymbol,
    EvaluateAtomFastPathUnstableSymbol,
    EvaluateAtomFastPathAtom,
    EvaluateAtomFastPathCall,
    EvaluateCallTotal,
    EvaluateCallHeadEval,
    EvaluateCallResumeAfterHead,
    EvaluateCallDispatch,
    CallStageSpecialForm,
    CallStagePrepareArguments,
    CallStageListable,
    CallStageUpValues,
    CallStageDownValues,
    CallStageSubValues,
    CallStageOrdinaryBuiltin,
    CallStageFunction,
    PrepareArgumentsTotal,
    PrepareArgumentsEvaluateArg,
    DefinitionRhsTotal,
    DefinitionRhsEvaluate,
    DownValuesDirectDefaultLookup,
    DownValuesCompiledMatcher,
    SubValuesCompiledMatcher,
    SetRhsEvaluate,
    SetRhsSuspend,
    SetFinish,
    SetTryListDestructuring,
    SetTryAssociationLvalue,
    SetPrepareLhs,
    WhileTestEvaluate,
    WhileTestSuspend,
    WhileBodyEvaluate,
    WhileBodySuspend,
    CompoundItemEvaluate,
    CompoundItemSuspend,
    FunctionApplyEvaluate,
    CatchEvalTotal,
    CatchBodyEvaluate,
    CatchResumeAfterBody,
    ModuleTotal,
    ModuleInitializers,
    ModuleInitializer,
    ModuleBody,
}

impl PhaseKey {
    pub(in crate::runtime) const ALL: [PhaseKey; 50] = [
        PhaseKey::EvaluateTotal,
        PhaseKey::EvaluateOnceUnstable,
        PhaseKey::EvaluateInnerUnstableTotal,
        PhaseKey::EvaluateInnerUnstableSymbol,
        PhaseKey::EvaluateInnerUnstableCall,
        PhaseKey::EvaluateInnerUnstableAtom,
        PhaseKey::EvaluateAtomFastPathTotal,
        PhaseKey::EvaluateAtomFastPathStableSymbol,
        PhaseKey::EvaluateAtomFastPathUnstableSymbol,
        PhaseKey::EvaluateAtomFastPathAtom,
        PhaseKey::EvaluateAtomFastPathCall,
        PhaseKey::EvaluateCallTotal,
        PhaseKey::EvaluateCallHeadEval,
        PhaseKey::EvaluateCallResumeAfterHead,
        PhaseKey::EvaluateCallDispatch,
        PhaseKey::CallStageSpecialForm,
        PhaseKey::CallStagePrepareArguments,
        PhaseKey::CallStageListable,
        PhaseKey::CallStageUpValues,
        PhaseKey::CallStageDownValues,
        PhaseKey::CallStageSubValues,
        PhaseKey::CallStageOrdinaryBuiltin,
        PhaseKey::CallStageFunction,
        PhaseKey::PrepareArgumentsTotal,
        PhaseKey::PrepareArgumentsEvaluateArg,
        PhaseKey::DefinitionRhsTotal,
        PhaseKey::DefinitionRhsEvaluate,
        PhaseKey::DownValuesDirectDefaultLookup,
        PhaseKey::DownValuesCompiledMatcher,
        PhaseKey::SubValuesCompiledMatcher,
        PhaseKey::SetRhsEvaluate,
        PhaseKey::SetRhsSuspend,
        PhaseKey::SetFinish,
        PhaseKey::SetTryListDestructuring,
        PhaseKey::SetTryAssociationLvalue,
        PhaseKey::SetPrepareLhs,
        PhaseKey::WhileTestEvaluate,
        PhaseKey::WhileTestSuspend,
        PhaseKey::WhileBodyEvaluate,
        PhaseKey::WhileBodySuspend,
        PhaseKey::CompoundItemEvaluate,
        PhaseKey::CompoundItemSuspend,
        PhaseKey::FunctionApplyEvaluate,
        PhaseKey::CatchEvalTotal,
        PhaseKey::CatchBodyEvaluate,
        PhaseKey::CatchResumeAfterBody,
        PhaseKey::ModuleTotal,
        PhaseKey::ModuleInitializers,
        PhaseKey::ModuleInitializer,
        PhaseKey::ModuleBody,
    ];

    pub(in crate::runtime) const fn name(self) -> &'static str {
        match self {
            PhaseKey::EvaluateTotal => "evaluate.total",
            PhaseKey::EvaluateOnceUnstable => "evaluate.once_unstable",
            PhaseKey::EvaluateInnerUnstableTotal => "evaluate_inner_unstable.total",
            PhaseKey::EvaluateInnerUnstableSymbol => "evaluate_inner_unstable.symbol",
            PhaseKey::EvaluateInnerUnstableCall => "evaluate_inner_unstable.call",
            PhaseKey::EvaluateInnerUnstableAtom => "evaluate_inner_unstable.atom",
            PhaseKey::EvaluateAtomFastPathTotal => "evaluate_atom_fast_path.total",
            PhaseKey::EvaluateAtomFastPathStableSymbol => "evaluate_atom_fast_path.stable_symbol",
            PhaseKey::EvaluateAtomFastPathUnstableSymbol => {
                "evaluate_atom_fast_path.unstable_symbol"
            }
            PhaseKey::EvaluateAtomFastPathAtom => "evaluate_atom_fast_path.atom",
            PhaseKey::EvaluateAtomFastPathCall => "evaluate_atom_fast_path.call",
            PhaseKey::EvaluateCallTotal => "evaluate_call.total",
            PhaseKey::EvaluateCallHeadEval => "evaluate_call.head_eval",
            PhaseKey::EvaluateCallResumeAfterHead => "evaluate_call.resume_after_head",
            PhaseKey::EvaluateCallDispatch => "evaluate_call.dispatch",
            PhaseKey::CallStageSpecialForm => "call.stage.special_form",
            PhaseKey::CallStagePrepareArguments => "call.stage.prepare_arguments",
            PhaseKey::CallStageListable => "call.stage.listable",
            PhaseKey::CallStageUpValues => "call.stage.up_values",
            PhaseKey::CallStageDownValues => "call.stage.down_values",
            PhaseKey::CallStageSubValues => "call.stage.sub_values",
            PhaseKey::CallStageOrdinaryBuiltin => "call.stage.ordinary_builtin",
            PhaseKey::CallStageFunction => "call.stage.function",
            PhaseKey::PrepareArgumentsTotal => "prepare_arguments.total",
            PhaseKey::PrepareArgumentsEvaluateArg => "prepare_arguments.evaluate_arg",
            PhaseKey::DefinitionRhsTotal => "definition.rhs.total",
            PhaseKey::DefinitionRhsEvaluate => "definition.rhs.evaluate",
            PhaseKey::DownValuesDirectDefaultLookup => "down_values.direct_default_lookup",
            PhaseKey::DownValuesCompiledMatcher => "down_values.compiled_matcher",
            PhaseKey::SubValuesCompiledMatcher => "sub_values.compiled_matcher",
            PhaseKey::SetRhsEvaluate => "set.rhs.evaluate",
            PhaseKey::SetRhsSuspend => "set.rhs.suspend",
            PhaseKey::SetFinish => "set.finish",
            PhaseKey::SetTryListDestructuring => "set.try_list_destructuring",
            PhaseKey::SetTryAssociationLvalue => "set.try_association_lvalue",
            PhaseKey::SetPrepareLhs => "set.prepare_lhs",
            PhaseKey::WhileTestEvaluate => "while.test.evaluate",
            PhaseKey::WhileTestSuspend => "while.test.suspend",
            PhaseKey::WhileBodyEvaluate => "while.body.evaluate",
            PhaseKey::WhileBodySuspend => "while.body.suspend",
            PhaseKey::CompoundItemEvaluate => "compound.item.evaluate",
            PhaseKey::CompoundItemSuspend => "compound.item.suspend",
            PhaseKey::FunctionApplyEvaluate => "function.apply.evaluate",
            PhaseKey::CatchEvalTotal => "catch.eval.total",
            PhaseKey::CatchBodyEvaluate => "catch.body.evaluate",
            PhaseKey::CatchResumeAfterBody => "catch.resume_after_body",
            PhaseKey::ModuleTotal => "module.eval.total",
            PhaseKey::ModuleInitializers => "module.resume_initializers",
            PhaseKey::ModuleInitializer => "module.initializer.evaluate",
            PhaseKey::ModuleBody => "module.body.evaluate",
        }
    }

    pub(in crate::runtime) fn from_name(phase: &'static str) -> Option<Self> {
        let index = match phase {
            "evaluate.total" => 0,
            "evaluate.once_unstable" => 1,
            "evaluate_inner_unstable.total" => 2,
            "evaluate_inner_unstable.symbol" => 3,
            "evaluate_inner_unstable.call" => 4,
            "evaluate_inner_unstable.atom" => 5,
            "evaluate_atom_fast_path.total" => 6,
            "evaluate_atom_fast_path.stable_symbol" => 7,
            "evaluate_atom_fast_path.unstable_symbol" => 8,
            "evaluate_atom_fast_path.atom" => 9,
            "evaluate_atom_fast_path.call" => 10,
            "evaluate_call.total" => 11,
            "evaluate_call.head_eval" => 12,
            "evaluate_call.resume_after_head" => 13,
            "evaluate_call.dispatch" => 14,
            "call.stage.special_form" => 15,
            "call.stage.prepare_arguments" => 16,
            "call.stage.listable" => 17,
            "call.stage.up_values" => 18,
            "call.stage.down_values" => 19,
            "call.stage.sub_values" => 20,
            "call.stage.ordinary_builtin" => 21,
            "call.stage.function" => 22,
            "prepare_arguments.total" => 23,
            "prepare_arguments.evaluate_arg" => 24,
            "definition.rhs.total" => 25,
            "definition.rhs.evaluate" => 26,
            "down_values.direct_default_lookup" => 27,
            "down_values.compiled_matcher" => 28,
            "sub_values.compiled_matcher" => 29,
            "set.rhs.evaluate" => 30,
            "set.rhs.suspend" => 31,
            "set.finish" => 32,
            "set.try_list_destructuring" => 33,
            "set.try_association_lvalue" => 34,
            "set.prepare_lhs" => 35,
            "while.test.evaluate" => 36,
            "while.test.suspend" => 37,
            "while.body.evaluate" => 38,
            "while.body.suspend" => 39,
            "compound.item.evaluate" => 40,
            "compound.item.suspend" => 41,
            "function.apply.evaluate" => 42,
            "catch.eval.total" => 43,
            "catch.body.evaluate" => 44,
            "catch.resume_after_body" => 45,
            "module.eval.total" => 46,
            "module.resume_initializers" => 47,
            "module.initializer.evaluate" => 48,
            "module.body.evaluate" => 49,
            _ => Self::ALL.len(),
        };
        Self::ALL.get(index).copied()
    }

    pub(in crate::runtime) const fn site(self) -> AdoptedSite {
        let policy = match self {
            PhaseKey::CallStageSpecialForm
            | PhaseKey::CallStagePrepareArguments
            | PhaseKey::CallStageListable
            | PhaseKey::CallStageUpValues
            | PhaseKey::CallStageDownValues
            | PhaseKey::CallStageSubValues
            | PhaseKey::CallStageOrdinaryBuiltin
            | PhaseKey::CallStageFunction
            | PhaseKey::DownValuesDirectDefaultLookup => Policy::OptionalExpr,
            PhaseKey::PrepareArgumentsTotal => Policy::Prepared,
            PhaseKey::DownValuesCompiledMatcher | PhaseKey::SubValuesCompiledMatcher => {
                Policy::Match
            }
            _ => Policy::Expr,
        };
        AdoptedSite { policy }
    }
}

struct PhaseEntry {
    key: PhaseKey,
    call: Option<Call>,
    _storage: Option<Storage>,
}

thread_local! {
    static PHASE_LIFO: std::cell::RefCell<Vec<PhaseEntry>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[inline(always)]
pub(in crate::runtime) fn open_phase(
    session: &crate::runtime::Session,
    key: PhaseKey,
    site: AdoptedSite,
) {
    let Some(call) = session.logical_phase_start(key.name(), site.policy) else {
        return;
    };
    push_phase(key, call);
}

pub(in crate::runtime) fn open_phase_from_active(key: PhaseKey) {
    let Some(call) = Call::start_from_active(
        AggregateKey::Runtime {
            phase: key.name(),
            source: crate::runtime::evaluation_profile_current_source_symbol(),
        },
        key.site().policy,
    ) else {
        return;
    };
    push_phase(key, call);
}

fn push_phase(key: PhaseKey, call: Call) {
    PHASE_LIFO.with_borrow_mut(|stack| {
        let storage = match executing_epoch() {
            Some(epoch) => match epoch.storage(std::mem::size_of::<PhaseEntry>() + 16) {
                Some(storage) => Some(storage),
                None => {
                    epoch.retire(Retire::DiagnosticCap);
                    None
                }
            },
            None => None,
        };
        stack.push(PhaseEntry {
            key,
            call: call.into(),
            _storage: storage,
        });
    });
}

fn take_phase(key: PhaseKey) -> Option<PhaseEntry> {
    PHASE_LIFO.with_borrow_mut(|stack| {
        let entry = stack.last()?;
        if entry.key != key {
            if let Some(call) = &entry.call {
                call.inner.epoch.fault();
            }
            return None;
        }
        stack.pop()
    })
}

// The adopted record body leaves this invocation open only for a direct
// Default pause. Select its consumer from that existing admission, without
// carrying the physical timing token through the recursive caller's frame.
#[cold]
#[inline(never)]
pub(in crate::runtime) fn direct_default_fallback_profiled() -> bool {
    PHASE_LIFO.with_borrow(|stack| match stack.last() {
        Some(PhaseEntry {
            key: PhaseKey::DownValuesDirectDefaultLookup,
            ..
        }) => true,
        _ => false,
    })
}

#[cold]
#[inline(never)]
pub(in crate::runtime) fn complete_phase(
    _session: &mut crate::runtime::Session,
    key: PhaseKey,
    outcome: super::RuntimeProfileOutcome,
    finish: impl FnOnce(Option<Call>),
) {
    let Some(entry) = take_phase(key) else {
        return;
    };
    let Some(call) = entry.call else {
        return;
    };
    if matches!(outcome, super::RuntimeProfileOutcome::InputRequired) {
        // The boundary waits on the process-wide stash. This body does not use
        // session, so the hot callers can keep the session argument dead.
        if let Some(boundary) = call.retain() {
            collector::stash_boundary(boundary);
        }
    } else {
        finish(call.into());
    }
}

#[cold]
#[inline(never)]
fn publish_stashed_phases_slow(session: &mut crate::runtime::Session) {
    // No owner means no selection. Other sessions' boundaries stay stashed.
    if session.pending_suspension.is_none() {
        return;
    }
    let control = session.request_interrupt_control.borrow().clone();
    let paused = collector::take_belonging(&control);
    session.flush_definition_boundaries();
    for boundary in paused {
        session.logical_insert_boundary(boundary, None, false);
    }
}

#[inline]
pub(in crate::runtime) fn open_logical_phase(
    session: &mut crate::runtime::Session,
    phase: &'static str,
) {
    if !crate::runtime::profiling::lexical_profile_enabled() {
        return;
    }
    if let Some(key) = PhaseKey::from_name(phase) {
        open_phase(session, key, key.site());
    }
}

#[inline]
pub(in crate::runtime) fn complete_logical_expr_defer_pause(
    session: &mut crate::runtime::Session,
    phase: &'static str,
    result: &Result<Expr, EvalError>,
) {
    if !crate::runtime::profiling::lexical_profile_enabled() {
        return;
    }
    complete_logical_expr_defer_pause_slow(session, phase, result)
}

#[cold]
#[inline(never)]
fn complete_logical_expr_defer_pause_slow(
    session: &mut crate::runtime::Session,
    phase: &'static str,
    result: &Result<Expr, EvalError>,
) {
    let Some(key) = PhaseKey::from_name(phase) else {
        return;
    };
    let outcome = <Expr as PhaseCompletion>::timing_outcome(result);
    if !matches!(outcome, super::RuntimeProfileOutcome::InputRequired) {
        complete_phase(session, key, outcome, |call| {
            finish_logical_expr(call, result)
        });
    }
}

#[inline]
pub(in crate::runtime) fn pause_phase_at_finish(
    session: &mut crate::runtime::Session,
    phase: &'static str,
) {
    if !crate::runtime::profiling::lexical_profile_enabled() {
        return;
    }
    pause_phase_at_finish_slow(session, phase)
}

#[cold]
#[inline(never)]
fn pause_phase_at_finish_slow(session: &mut crate::runtime::Session, phase: &'static str) {
    if let Some(key) = PhaseKey::from_name(phase) {
        complete_phase(
            session,
            key,
            super::RuntimeProfileOutcome::InputRequired,
            |_| {},
        );
    }
}

#[inline]
pub(in crate::runtime) fn complete_phase_error_at_finish(
    session: &mut crate::runtime::Session,
    token: &Option<crate::runtime::profiling::RuntimePathTimingToken>,
    error: &EvalError,
) {
    let Some(token) = token.as_ref() else {
        return;
    };
    complete_phase_error_at_finish_slow(session, token.key.phase, error)
}

#[cold]
#[inline(never)]
fn complete_phase_error_at_finish_slow(
    session: &mut crate::runtime::Session,
    phase: &'static str,
    error: &EvalError,
) {
    if let Some(key) = PhaseKey::from_name(phase) {
        complete_phase(session, key, super::RuntimeProfileOutcome::Error, |call| {
            finish_logical_error(call, error)
        });
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.inner.segment.take();
        if !self.inner.finished {
            self.inner
                .epoch
                .close(self.inner.record, Err(Retire::LastDrop));
        }
    }
}

pub(in crate::runtime) fn executing_epoch() -> Option<Arc<Epoch>> {
    segments::executing_epoch()
}

impl ProfileBoundary {
    /// A raw read only. This path never obtains a codec key or a resume token.
    pub(in crate::runtime) fn observe(&self, result: &Result<Slot, EvalError>) {
        use crate::runtime::suspension::ContinuationState;
        let Some(policy) = self.policy() else {
            return;
        };
        let outcome = match result {
            Err(EvalError::InputRequired { .. }) => return,
            Err(EvalError::Return { .. }) => Outcome::Return,
            Err(EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. }) => {
                Outcome::Throw
            }
            Err(EvalError::Cancelled) => Outcome::Cancelled,
            Err(_) => Outcome::Error,
            Ok(slot) => match (policy, slot) {
                (Policy::Incoming(outcome), Slot::Value(_)) => outcome,
                (Policy::Expr, Slot::Value(_)) => Outcome::Ok,
                (Policy::Expr, Slot::State(ContinuationState::OptionalExpr(Some(_))))
                    if self.has_runtime_key("definition.rhs.total") =>
                {
                    Outcome::Ok
                }
                // prepare_arguments' logical outcome is None. The typed queue
                // presents that completion as a value, same as the state arm.
                (Policy::OptionalExpr, Slot::Value(_))
                    if self.has_runtime_key("call.stage.prepare_arguments") =>
                {
                    Outcome::None
                }
                // A resumed value is the stage's produced expression: function,
                // ordinary builtin, and a direct definition flush all share it.
                (Policy::OptionalExpr, Slot::Value(_)) => Outcome::Some,
                (Policy::OptionalExpr, Slot::State(ContinuationState::PreparedArguments(_)))
                    if self.has_runtime_key("call.stage.prepare_arguments") =>
                {
                    Outcome::None
                }
                (Policy::ApplicableExpr, Slot::Value(_)) => Outcome::Some,
                (Policy::OptionalExpr, Slot::State(ContinuationState::OptionalExpr(value))) => {
                    if value.is_some() {
                        Outcome::Some
                    } else {
                        Outcome::None
                    }
                }
                (Policy::Bool, Slot::State(ContinuationState::Bool(_)))
                | (Policy::Prepared, Slot::State(ContinuationState::PreparedArguments(_)))
                | (Policy::Match, Slot::State(ContinuationState::MatchOutcome(_))) => Outcome::Ok,
                // The typed queue resumes these stages with the produced expression.
                // Queued finish records Ok for the same success.
                (Policy::Prepared, Slot::Value(_)) | (Policy::Match, Slot::Value(_)) => Outcome::Ok,
                _ => {
                    self.epoch.fault();
                    return;
                }
            },
        };
        self.complete(if let Policy::Incoming(incoming) = policy {
            incoming
        } else {
            outcome
        });
    }
}

#[cfg(test)]
pub(in crate::runtime) use super::tests::engine_support as test_support;

#[cfg(test)]
#[path = "../tests/evaluator.rs"]
mod evaluator;

#[cfg(test)]
#[path = "../tests/retained_pause.rs"]
mod retained_pause;

#[cfg(test)]
#[path = "../tests/definitions.rs"]
mod definitions;

#[cfg(test)]
#[path = "../tests/assignments.rs"]
mod assignments;

#[cfg(test)]
#[path = "../tests/lease_release.rs"]
mod lease_release;

#[cfg(test)]
#[path = "../tests/control.rs"]
mod control_tests;

// The suspension already has a profiling gate; retain its identity carrier
// while configured collection is deferred as well as while it is active.
// Keep configured && (enabled || cold configured fallback): round 10
// simplification added one instruction to drive_input_request on all 121
// resume labels. Any change to this shape must remeasure that row.
#[inline]
pub(in crate::runtime) fn resume_profile_configured() -> bool {
    super::lexical_profile_configured()
        && (super::lexical_profile_enabled() || resume_deferred_carrier())
}

#[cold]
#[inline(never)]
fn resume_deferred_carrier() -> bool {
    super::lexical_profile_configured()
}

#[cold]
pub(in crate::runtime) fn resume_profile_epoch() -> Option<Arc<Epoch>> {
    segments::executing_epoch()
        .filter(|epoch| epoch.is_valid())
        .or_else(epoch::current)
}

pub(in crate::runtime) mod completion;

#[inline]
pub(in crate::runtime) fn pause_call_stage_at_finish(
    session: &mut crate::runtime::Session,
    phase: &'static str,
) {
    if !crate::runtime::profiling::lexical_profile_enabled() {
        return;
    }
    pause_call_stage_at_finish_slow(session, phase)
}

#[cold]
#[inline(never)]
fn pause_call_stage_at_finish_slow(session: &mut crate::runtime::Session, phase: &'static str) {
    if let Some(key) = PhaseKey::from_name(phase) {
        if matches!(
            key,
            PhaseKey::CallStageDownValues
                | PhaseKey::CallStageSubValues
                | PhaseKey::CallStageUpValues
                | PhaseKey::DownValuesDirectDefaultLookup
        ) {
            // These definition producers return the witnessed Option consumed next.
            // The witnessed dispatch consumer has just been pushed; bind this
            // invocation before another push can replace its insertion handle.
            let Some(entry) = take_phase(key) else {
                return;
            };
            let Some(call) = entry.call else {
                return;
            };
            if let Some(boundary) = call.retain() {
                session.logical_insert_definition_stage_before_consumer(boundary);
            }
        } else {
            complete_phase(
                session,
                key,
                super::RuntimeProfileOutcome::InputRequired,
                |_| {},
            );
        }
        // The fixed-point witness has not pushed its R/G consumer yet.
        // All other finish pauses follow their witnessed consumer.
        if key != PhaseKey::EvaluateOnceUnstable {
            publish_stashed_phases_slow(session);
        }
    }
}

#[cfg(test)]
#[path = "../tests/brief712_probe.rs"]
mod brief712_probe;

#[cfg(test)]
#[path = "../tests/brief713_cleanup.rs"]
mod brief713_cleanup;

#[cfg(test)]
pub(in crate::runtime) use budget::BudgetProbe;

#[cfg(test)]
#[path = "../tests/budget_witness.rs"]
pub(in crate::runtime) mod budget_witness;

#[cfg(test)]
#[path = "../tests/default_fallback.rs"]
mod default_fallback;

#[cfg(any(test, feature = "suspension-vm"))]
impl Call {
    pub(in crate::runtime) fn vm_epoch(&self) -> &Arc<Epoch> {
        &self.inner.epoch
    }

    pub(in crate::runtime) fn vm_park(
        self,
        input: bool,
        explicit: bool,
    ) -> Option<Arc<ProfileBoundary>> {
        if input && !explicit {
            self.retain()
        } else if input {
            self.pause()
        } else {
            self.into_boundary()
        }
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
impl ProfileBoundary {
    pub(in crate::runtime) fn vm_resume_segment(&self) -> Option<segments::Segment> {
        let path = self.epoch.path(self.record)?;
        segments::restore(&self.epoch, &path)
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
impl ProfileBoundary {
    pub(in crate::runtime) fn vm_retain(&self) {
        self.epoch.observe_silent_retention(self.record);
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
mod vm;
#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) use vm::Invocation;
#[cfg(test)]
pub(in crate::runtime) use vm::observe;
