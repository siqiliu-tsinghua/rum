//! Profiling ranges use ordinary bytecode PCs. They never consume a guest
//! instruction or an operand. Only record identities cross a host wait.
use super::bytecode::Program;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::profiling::logical::{
    AggregateKey, Call, Outcome, Policy, ProfileBoundary, Retire, error_outcome, segments::Segment,
};
use crate::runtime::suspension::AbandonReason;
use crate::runtime::{EvalError, Session, evaluation_profile_current_source_symbol};
use rum_core::Symbol;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(super) enum Site {
    Arguments,
    Builtin(Symbol, usize),
}

pub(super) type Range = (usize, usize, Site);

#[derive(Default, rum_derive::FrameRootTrace)]
pub(super) struct Plan {
    sites: BTreeMap<(usize, usize), Vec<(usize, Site)>>,
    // A compiled rule can be reused at a different scan index after Set.
    pub(super) selected: Option<(Symbol, usize)>,
}

impl Plan {
    pub(super) fn install(&mut self, block: usize, ranges: Vec<Range>) {
        for (start, end, site) in ranges.into_iter().rev() {
            if end > start {
                self.sites
                    .entry((block, start))
                    .or_default()
                    .push((end, site));
            }
        }
    }

    /// A computed call has no inline operands, or skips a speculative
    /// argument range. A compact Call reheaded after its arguments ran
    /// appends Local instructions instead: no source range to transfer.
    pub(super) fn transfers_arguments(&self, block: usize, next: usize, end: usize) -> bool {
        next == end
            || self.sites.get(&(block, next)).is_some_and(|ranges| {
                ranges
                    .iter()
                    .any(|(stop, site)| *stop + 1 == end && matches!(site, Site::Arguments))
            })
    }

    #[cfg(test)]
    pub(super) fn has_ranges(&self, block: usize) -> bool {
        self.sites
            .range((block, 0)..=(block, usize::MAX))
            .next()
            .is_some()
    }

    pub(super) fn truncate(&mut self, blocks: usize) {
        self.sites.split_off(&(blocks, 0));
    }
}

struct Extent {
    depth: usize,
    end: usize,
    source: Option<Symbol>,
    success: Outcome,
}

enum Token {
    Open(Call),
    Resumed(Arc<ProfileBoundary>, Option<Segment>),
}

#[derive(Default)]
pub(super) struct Active(Vec<(Extent, Token)>);

pub(super) struct Parked(Vec<(Extent, Arc<ProfileBoundary>)>);

// Logical records contain diagnostic identities and timing storage only.
// Their budget belongs to the profiler and they retain no guest expressions.
impl FrameRootTrace for Parked {
    fn trace_roots(&self, _: &mut dyn FrameRootVisitor) {}
}

impl Active {
    pub(super) fn resume(parked: Option<Box<Parked>>) -> Self {
        let mut active = Self::default();
        if let Some(parked) = parked {
            for (extent, record) in parked.0 {
                let segment = record.vm_resume_segment();
                active.0.push((extent, Token::Resumed(record, segment)));
            }
        }
        active
    }

    fn start(&mut self, s: &Session, extent: Extent, key: AggregateKey, policy: Policy) {
        if let Some(call) = Call::start(s, key, policy) {
            self.0.push((extent, Token::Open(call)));
        }
    }

    fn runtime(
        &mut self,
        s: &Session,
        depth: usize,
        end: usize,
        phase: &'static str,
        source: Option<Symbol>,
    ) {
        self.start(
            s,
            Extent {
                depth,
                end,
                source,
                success: Outcome::Ok,
            },
            AggregateKey::Runtime { phase, source },
            Policy::Expr,
        );
    }

    fn source(&self) -> Option<Symbol> {
        self.0
            .last()
            .and_then(|(extent, _)| extent.source)
            .or_else(evaluation_profile_current_source_symbol)
    }

    /// The operand range moved out of inline bytecode. The Prepared
    /// frame has no PCs: its return, unwind or retirement closes this
    /// extent at the cursor's depth, before lookup or the callable body.
    pub(super) fn application_arguments(&mut self, s: &Session, depth: usize) {
        self.runtime(s, depth, 0, "prepare_arguments.total", self.source());
    }

    pub(super) fn instruction(
        &mut self,
        s: &Session,
        plan: &mut Plan,
        block: usize,
        len: usize,
        pc: usize,
        depth: usize,
    ) {
        self.close_while(|extent| extent.depth == depth && extent.end == pc, None);
        let mut source = self.source();
        if pc == 0 {
            if let Some((symbol, index)) = plan.selected.take() {
                source = Some(symbol);
                if crate::runtime::profiling::vm_definition_timing_enabled() {
                    self.start(
                        s,
                        Extent {
                            depth,
                            end: len,
                            source,
                            success: Outcome::Some,
                        },
                        AggregateKey::Definition {
                            kind: "down_value_rhs_eval",
                            symbol,
                            index: index.min(u32::MAX as usize) as u32,
                        },
                        Policy::OptionalExpr,
                    );
                }
                self.runtime(s, depth, len, "definition.rhs.total", source);
            }
            self.runtime(s, depth, len, "evaluate.total", source);
        }
        if let Some(ranges) = plan.sites.get(&(block, pc)) {
            for &(end, site) in ranges {
                match site {
                    Site::Arguments => {
                        self.runtime(s, depth, end, "prepare_arguments.total", source)
                    }
                    Site::Builtin(symbol, arity)
                        if crate::runtime::profiling::vm_builtin_timing_enabled() =>
                    {
                        self.start(
                            s,
                            Extent {
                                depth,
                                end,
                                source,
                                success: Outcome::Ok,
                            },
                            AggregateKey::Builtin {
                                symbol,
                                source,
                                arity: arity.min(u16::MAX as usize) as u16,
                            },
                            Policy::Expr,
                        );
                    }
                    Site::Builtin(..) => (),
                }
            }
        }
    }

    fn close_while(&mut self, predicate: impl Fn(&Extent) -> bool, error: Option<&EvalError>) {
        while self.0.last().is_some_and(|(extent, _)| predicate(extent)) {
            if let Some((extent, token)) = self.0.pop() {
                let outcome = error.map_or(extent.success, error_outcome);
                match token {
                    Token::Open(call) => call.finish(outcome),
                    Token::Resumed(boundary, segment) => {
                        drop(segment);
                        boundary.complete(outcome);
                    }
                }
            }
        }
    }

    pub(super) fn returned(&mut self, depth: usize, error: Option<&EvalError>) {
        self.close_while(|extent| extent.depth >= depth, error);
    }

    pub(super) fn park(&mut self, input: bool) -> Option<Box<Parked>> {
        if self.0.is_empty() {
            return None;
        }
        let mut parked = Vec::new();
        while let Some((extent, token)) = self.0.pop() {
            let boundary = match token {
                Token::Open(call) => call.vm_park(input),
                Token::Resumed(boundary, segment) => {
                    if input {
                        if let Some(segment) = &segment {
                            segment.pause();
                        }
                    }
                    drop(segment);
                    Some(boundary)
                }
            };
            if let Some(boundary) = boundary {
                parked.push((extent, boundary));
            }
        }
        parked.reverse();
        Some(Box::new(Parked(parked)))
    }

    pub(super) fn retire(&mut self, depth: usize, reason: AbandonReason) {
        while self
            .0
            .last()
            .is_some_and(|(extent, _)| extent.depth >= depth)
        {
            if let Some((_, token)) = self.0.pop() {
                match token {
                    Token::Open(call) => {
                        if let Some(boundary) = call.vm_park(true) {
                            boundary.abandon(Retire::Structural(reason));
                        }
                    }
                    Token::Resumed(boundary, segment) => {
                        drop(segment);
                        boundary.abandon(Retire::Structural(reason));
                    }
                }
            }
        }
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
        for (_, record) in self.0.iter().rev() {
            record.abandon(Retire::Structural(reason));
        }
    }
}

impl Program {
    pub(super) fn selected_rule(&mut self, symbol: Symbol, index: usize) {
        if let Some(plan) = &mut self.profile {
            plan.selected = Some((symbol, index));
        }
    }
}
