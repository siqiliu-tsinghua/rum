//! Dispatch belongs to the scan. A candidate owns a matcher until its
//! Boolean is consumed. A selected RHS has a distinct return handler.
use super::*;
use crate::runtime::RuleApplicationSource as Source;

#[derive(Clone, Copy, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Rule {
    pub(in crate::runtime::vm) symbol: Symbol,
    pub(in crate::runtime::vm) index: usize,
}

fn dispatch_kind(source: Option<Source>) -> Option<&'static str> {
    match source {
        Some(Source::DownValue) => Some("down_value"),
        Some(Source::SubValue) => Some("sub_value"),
        Some(Source::UpValue) => Some("up_value"),
        _ => None,
    }
}

impl Turn<'_> {
    pub(in crate::runtime::vm) fn enter_scan(&mut self, s: &Session, phase: Phase, symbol: Symbol) {
        let depth = self.depth;
        let a = &mut self.active;
        if let Some(top) = a.0.last().filter(|l| l.extent.depth == depth) {
            if top.extent.end == End::Direct
                || top.extent.end == End::Stage
                    && matches!(top.extent.key, AggregateKey::Runtime { phase: current, .. } if current == phase.name())
            {
                return;
            }
        }
        a.close(depth, End::Stage, None);
        a.phase(s, depth, End::Stage, phase, Outcome::None);
        if phase == Phase::CallStageDownValues {
            s.record_profile_down_value_scan(&symbol);
            if symbol.is_system_name("Default") {
                a.phase(
                    s,
                    depth,
                    End::Direct,
                    Phase::DownValuesDirectDefaultLookup,
                    Outcome::None,
                );
            }
        }
    }

    pub(in crate::runtime::vm) fn direct_miss(&mut self) {
        self.active.close(self.depth, End::Direct, None);
    }

    pub(in crate::runtime::vm) fn compact_down(&mut self, s: &Session, symbol: Symbol) {
        self.enter_scan(s, Phase::CallStageDownValues, symbol);
    }

    pub(in crate::runtime::vm) fn fast_outcome(&self, symbol: Symbol, hit: bool) {
        profiling::record_profile_definition_dispatch_candidate("down_value", &symbol);
        profiling::record_profile_definition_dispatch_fast_outcome("down_value", &symbol, hit);
    }

    /// A compact RHS returns via its Code frame instead of a scan cursor.
    /// Its entire scan and rule live at that frame's depth before emission.
    pub(in crate::runtime::vm) fn compact_rhs(
        &mut self,
        s: &Session,
        source: Source,
        symbol: Symbol,
        index: usize,
    ) {
        if let Some(live) = self
            .active
            .0
            .last_mut()
            .filter(|l| l.extent.depth == self.depth && l.extent.end == End::Stage)
        {
            live.extent.success = Outcome::Some;
        }
        self.selected(s, Some(source), Rule { symbol, index }, true);
    }

    pub(in crate::runtime::vm) fn candidate(&self, source: Option<Source>, rule: Rule) {
        if let Some(kind) = dispatch_kind(source) {
            profiling::record_profile_definition_dispatch_candidate(kind, &rule.symbol);
        }
    }

    pub(in crate::runtime::vm) fn skipped(&self, source: Option<Source>, rule: Rule) {
        if let Some(kind) = dispatch_kind(source) {
            profiling::record_profile_definition_dispatch_prefilter_skip(kind, &rule.symbol);
        }
    }

    pub(in crate::runtime::vm) fn matching(&mut self, s: &Session, source: Option<Source>) {
        let phase = match source {
            Some(Source::DownValue) => Phase::DownValuesCompiledMatcher,
            Some(Source::SubValue) => Phase::SubValuesCompiledMatcher,
            _ => return,
        };
        self.active
            .phase(s, self.depth, End::Match, phase, Outcome::Ok);
    }

    pub(in crate::runtime::vm) fn matched(
        &mut self,
        source: Option<Source>,
        rule: Rule,
        hit: bool,
    ) {
        self.active.close(self.depth, End::Match, None);
        if let Some(kind) = dispatch_kind(source) {
            profiling::record_profile_definition_dispatch_matcher_outcome(kind, &rule.symbol, hit);
        }
    }

    pub(in crate::runtime::vm) fn miss(&mut self) {
        self.active.close(self.depth, End::Direct, None);
        self.active.close(self.depth, End::Stage, None);
    }

    pub(in crate::runtime::vm) fn selected(
        &mut self,
        s: &Session,
        source: Option<Source>,
        rule: Rule,
        evaluates: bool,
    ) {
        let kind = match source {
            Some(Source::DownValue) => "down_value_rhs_eval",
            Some(Source::SubValue) => "sub_value_rhs_eval",
            Some(Source::UpValue) => "up_value_rhs_eval",
            _ => return,
        };
        self.active.selected(
            s,
            self.depth,
            End::Definition,
            kind,
            rule.symbol,
            rule.index,
            evaluates,
        );
    }

    pub(in crate::runtime::vm) fn finish_definition(self) {
        self.active.close(self.depth, End::Rhs, None);
        self.active.close(self.depth, End::Definition, None);
        self.active.selected_stages(self.depth);
    }
}

impl Active {
    fn selected_stages(&mut self, depth: usize) {
        for live in self.0.iter_mut().rev().take_while(|live| {
            live.extent.depth == depth && matches!(live.extent.end, End::Stage | End::Direct)
        }) {
            live.extent.success = Outcome::Some;
        }
        self.close(depth, End::Direct, None);
        self.close(depth, End::Stage, None);
    }

    pub(in crate::runtime::vm) fn consume_return(&mut self, depth: usize, err: &EvalError) {
        self.complete_while(
            |e| {
                e.depth >= depth && !(e.depth == depth && matches!(e.end, End::Stage | End::Direct))
            },
            Some(err),
            Some(depth),
        );
        self.selected_stages(depth);
    }
}

impl super::super::machine::Machine {
    pub(in crate::runtime::vm) fn child_profile<'a>(
        &self,
        profile: &'a mut Active,
    ) -> Option<Turn<'a>> {
        self.program
            .profile
            .as_ref()
            .map(|_| profile.turn(self.frames.len() + 1))
    }
}
