//! A range belongs to an actual VM continuation. Its end is a PC, a
//! cursor watermark or the return of a frame. Only the record identity and
//! its completion contract travel with a suspended machine. Clocks, source
//! guards and execution segments are always local to the running thread.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::profiling::{
    self, Physical,
    logical::{
        AggregateKey, Call, Epoch, Invocation, Outcome, PhaseKey as Phase, Policy, ProfileBoundary,
        Retire, Storage, error_outcome, segments::Segment,
    },
};
use crate::runtime::suspension::AbandonReason;
use crate::runtime::{
    EvalError, Session, evaluation_cache::EvaluationProfileSourceGuard,
    evaluation_profile_current_source_symbol, evaluation_profile_definition_source,
};
use rum_core::Symbol;
use std::sync::Arc;

mod plan;
pub(super) use plan::{Plan, Range, Site};
mod definitions;
mod live;
mod ranges;
pub(super) use definitions::Rule;

pub(super) struct Turn<'a> {
    active: &'a mut Active,
    depth: usize,
}

impl Active {
    pub(super) fn turn(&mut self, depth: usize) -> Turn<'_> {
        Turn {
            active: self,
            depth,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Pc(usize),
    Frame,
    Next,
    Stage,
    Direct,
    Match,
    Definition,
    Rhs,
    Probe,
    Work(usize),
}

struct Extent {
    depth: usize,
    end: End,
    key: AggregateKey,
    source: Option<Symbol>,
    success: Outcome,
    explicit: bool,
    incoming: bool,
}

enum Token {
    Open(Invocation),
    Resumed(Arc<ProfileBoundary>, Option<Segment>),
}

struct Live {
    extent: Extent,
    token: Token,
    clock: Option<Physical>,
    _source: Option<EvaluationProfileSourceGuard>,
}

#[derive(Default)]
pub(super) struct Active(Vec<Live>, Option<(Arc<Epoch>, Storage)>);

struct Saved {
    extent: Extent,
    record: Arc<ProfileBoundary>,
    sample: bool,
}

pub(super) struct Parked(Vec<Saved>);

// Diagnostic identities have no guest payload. Account for the buffer that
// belongs to the VM separately from records charged to the profiling epoch.
impl FrameRootTrace for Parked {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.0.capacity(), size_of::<Saved>());
    }
}

impl Active {
    fn close_while(&mut self, predicate: impl Fn(&Extent) -> bool, error: Option<&EvalError>) {
        self.complete_while(predicate, error, None);
    }

    fn complete_while(
        &mut self,
        predicate: impl Fn(&Extent) -> bool,
        mut error: Option<&EvalError>,
        handler: Option<usize>,
    ) {
        while self.0.last().is_some_and(|live| predicate(&live.extent)) {
            if let Some(live) = self.0.pop() {
                let outcome = if live.extent.incoming {
                    live.extent.success
                } else {
                    error.map_or(live.extent.success, error_outcome)
                };
                let rhs = live.extent.end == End::Rhs;
                let depth = live.extent.depth;
                if live.finish(outcome) && rhs {
                    error = Physical::finish_rhs(error, handler == Some(depth));
                }
            }
        }
    }

    pub(super) fn close(&mut self, depth: usize, end: End, error: Option<&EvalError>) {
        self.close_while(|e| e.depth == depth && e.end == end, error);
    }

    pub(super) fn returned(&mut self, depth: usize, error: Option<&EvalError>) {
        self.close_while(|extent| extent.depth >= depth, error);
    }

    pub(super) fn park(&mut self, input: bool) -> Option<Box<Parked>> {
        if self.0.is_empty() {
            return None;
        }
        let mut parked = Vec::with_capacity(self.0.len());
        while let Some(live) = self.0.pop() {
            if let Some(saved) = live.save(input) {
                parked.push(saved);
            }
        }
        parked.reverse();
        Some(Box::new(Parked(parked)))
    }

    pub(super) fn retire(&mut self, depth: usize, reason: AbandonReason) {
        while self.0.last().is_some_and(|live| live.extent.depth >= depth) {
            if let Some(saved) = self.0.pop().and_then(|live| live.save(false)) {
                saved.record.abandon(Retire::Structural(reason));
            }
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        // Panic unwinds child sources and timing segments before parents.
        while self.0.pop().is_some() {}
    }
}

impl super::machine::Machine {
    /// A synchronous callback's child parks first. Keep its records after
    /// the caller's without ever putting thread-local segments in Session.
    pub(super) fn park_profile(&mut self, active: &mut Active, input: bool) {
        if let Some(mut parent) = active.park(input) {
            if let Some(mut child) = self.take_profile() {
                parent.0.append(&mut child.0);
            }
            self.state.get_or_insert_default().profile = Some(parent);
        }
    }
}

impl Parked {
    pub(super) fn abandon(&self, reason: AbandonReason) {
        for saved in self.0.iter().rev() {
            saved.record.abandon(Retire::Structural(reason));
        }
    }
}
