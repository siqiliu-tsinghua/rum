//! Ordered definition lookup. Upvalues and direct Default entries are captured
//! on entry. Ordinary downvalues and subvalues are consulted at each new index.
use super::super::bytecode::Program;
use super::super::profile::{Rule, Turn};
use super::*;

mod hit;

#[derive(FrameRootTrace)]
struct Candidate {
    lhs: Expr,
    rhs: Expr,
    splice: bool,
    matcher: MatcherNode,
    revision: u64,
    source: Option<RuleApplicationSource>,
    identity: Rule,
}

macro_rules! candidate {
    ($rule:expr, $source:expr, $symbol:expr, $index:expr) => {{
        let rule = $rule;
        let source = $source;
        #[cfg(test)]
        tests::note_clone(source);
        Candidate {
            lhs: rule.lhs.clone(),
            rhs: rule.rhs.clone(),
            splice: rule.rhs_may_splice_without_bindings,
            matcher: rule.matcher.clone(),
            revision: rule.matcher_attribute_revision,
            source,
            identity: Rule {
                symbol: $symbol,
                index: $index,
            },
        }
    }};
}

#[derive(Clone, Copy, FrameRootTrace)]
enum Table {
    Down(Symbol),
    Sub(Symbol),
}

#[derive(FrameRootTrace)]
pub(super) struct Scan {
    original: Expr,
    normalized: Expr,
    prior: Vec<(Candidate, Expr)>,
    table: Option<Table>,
    index: usize,
    /// Terminal action on a miss; the alternate args retain unconsumed
    /// Unevaluated wrappers through any number of suspended guards.
    build: Option<(Symbol, Option<SharedArgs>)>,
}

enum Next<'s> {
    Check((Candidate, Expr)),
    Bound(hit::Subvalue<'s>),
}

impl Scan {
    fn new(
        s: &mut Session,
        head: Expr,
        args: SharedArgs,
        build: Option<(Symbol, Option<SharedArgs>)>,
    ) -> Self {
        use RuleApplicationSource::UpValue;
        let sym = expr_as_symbol(&head).copied();
        let table = sym.map(Table::Down).or_else(|| {
            base_head_symbol_of_nested_call(&head)
                .copied()
                .map(Table::Sub)
        });
        let original = Expr::call_with_shared_args(head.clone(), args.clone());
        let attributes = s.call_preparation_metadata(&head).attributes();
        let normalized = s.normalize_definition_candidate_for_matching(&original, attributes);
        let mut prior = Vec::new();
        if s.has_up_value_definitions && !attributes.contains(Attribute::HoldAllComplete) {
            for symbol in collect_upvalue_candidate_symbols(&args) {
                if let Some(d) = s.definitions.get(&symbol) {
                    prior.extend(d.up_values.iter().enumerate().map(|(i, r)| {
                        (candidate!(r, Some(UpValue), symbol, i), normalized.clone())
                    }));
                }
            }
        }
        if let Some(definition) = sym
            .filter(|n| n.is_system_name("Default"))
            .and_then(|n| s.definitions.get(&n))
        {
            let position = match args.as_ref() {
                [_] => Some(1),
                [_, pos] => expr_as_non_negative_usize(pos).filter(|&i| i > 0),
                _ => None,
            };
            if let Some(position) = position {
                let owner = &args[0];
                for key in [
                    Expr::call(head.clone(), vec![owner.clone()]),
                    Expr::call(head, vec![owner.clone(), Expr::integer(position.into())]),
                ] {
                    for (i, rule) in definition
                        .down_values
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.lhs == key)
                    {
                        prior.push((
                            candidate!(rule, None, Symbol::system("Default"), i),
                            key.clone(),
                        ));
                    }
                }
            }
        }
        prior.reverse();
        Self {
            original,
            normalized,
            prior,
            table,
            index: 0,
            build,
        }
    }

    fn enter(&self, s: &Session, p: &mut Turn<'_>) {
        use profiling::logical::PhaseKey::*;
        let stage = match self.prior.last() {
            Some((candidate, _)) if candidate.source.is_some() => {
                Some((CallStageUpValues, candidate.identity.symbol))
            }
            _ => match self.table {
                Some(Table::Down(symbol)) => Some((CallStageDownValues, symbol)),
                Some(Table::Sub(symbol)) => Some((CallStageSubValues, symbol)),
                None => None,
            },
        };
        if let Some((phase, symbol)) = stage {
            p.enter_scan(s, phase, symbol);
            if !self
                .prior
                .last()
                .is_some_and(|(rule, _)| rule.source.is_none())
            {
                p.direct_miss();
            }
        }
    }

    /// Only an already complete match can borrow the live rule, and only
    /// for this turn. Any matcher that can suspend gets an owned pair.
    fn next<'s>(
        &mut self,
        s: &'s Session,
        mut profile: Option<&mut Turn<'_>>,
        reuse: Option<(&Program, &SymbolExprMap)>,
    ) -> Option<Next<'s>> {
        loop {
            if let Some(p) = &mut profile {
                self.enter(s, p);
            }
            let profile = profile.as_deref();
            if let Some(pair) = self.prior.pop() {
                if pair.0.admit(s, &pair.1, profile) {
                    return Some(Next::Check(pair));
                }
                continue;
            }
            let index = self.index;
            self.index += 1;
            match self.table? {
                Table::Down(name) => {
                    let rules = &s.definitions.get(&name)?.down_values;
                    let mut rule = rules.get(index)?;
                    while rule.lhs_is_ground && strip_hold_pattern(&rule.lhs) != &self.normalized {
                        if profile.is_some() {
                            profiling::record_profile_definition_dispatch_candidate(
                                "down_value",
                                &name,
                            );
                            profiling::record_profile_definition_dispatch_fast_outcome(
                                "down_value",
                                &name,
                                false,
                            );
                        }
                        rule = rules.get(self.index)?;
                        self.index += 1;
                    }
                    let rule = candidate!(
                        rule,
                        Some(RuleApplicationSource::DownValue),
                        name,
                        self.index - 1
                    );
                    let target = self.normalized.clone();
                    if rule.admit(s, &target, profile) {
                        return Some(Next::Check((rule, target)));
                    }
                }
                Table::Sub(symbol) => {
                    // Borrow just this live rule. An earlier guard may have
                    // replaced it. Check it once against the normalized call.
                    let rule = s.definitions.get(&symbol)?.sub_values.get(index)?;
                    let source = Some(RuleApplicationSource::SubValue);
                    let identity = Rule { symbol, index };
                    match admit(
                        s,
                        profile,
                        source,
                        identity,
                        &rule.lhs,
                        &rule.matcher,
                        rule.matcher_attribute_revision,
                        &self.normalized,
                    ) {
                        Admission::Reject => continue,
                        Admission::Current(bindings) => {
                            if let Some(hit) =
                                hit::Subvalue::new(s, reuse, rule, identity, bindings)
                            {
                                return Some(Next::Bound(hit));
                            }
                        }
                        Admission::Check => (),
                    }
                    return Some(Next::Check((
                        candidate!(rule, source, symbol, index),
                        self.normalized.clone(),
                    )));
                }
            }
        }
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.prior.capacity(), size_of::<(Candidate, Expr)>());
        if let Some((_, Some(args))) = &self.build {
            super::super::resources::visit_args(args, v);
        }
        for (candidate, _) in &self.prior {
            matching::visit_capacity(&candidate.matcher, v);
        }
    }
}

impl Candidate {
    fn admit(&self, s: &Session, target: &Expr, profile: Option<&Turn<'_>>) -> bool {
        let admission = admit(
            s,
            profile,
            self.source,
            self.identity,
            &self.lhs,
            &self.matcher,
            self.revision,
            target,
        );
        !matches!(admission, Admission::Reject)
    }
}

enum Admission {
    Reject,
    Check,
    Current(SymbolExprMap),
}

#[inline]
fn admit(
    s: &Session,
    profile: Option<&Turn<'_>>,
    source: Option<RuleApplicationSource>,
    identity: Rule,
    lhs: &Expr,
    matcher: &MatcherNode,
    revision: u64,
    target: &Expr,
) -> Admission {
    if let Some(p) = profile {
        p.candidate(source, identity);
    }
    if s.definition_lhs_could_match_candidate(lhs, matcher, target) {
        match s.vm_nested_definition_match(lhs, matcher, revision, target) {
            None => return Admission::Check,
            Some(hit) if hit.matched => return Admission::Current(hit.bindings),
            Some(_) => (),
        }
    }
    if let Some(p) = profile {
        p.skipped(source, identity);
    }
    Admission::Reject
}

#[derive(FrameRootTrace)]
pub(super) struct Matched {
    scan: Box<Scan>,
    lhs: Expr,
    rhs: Expr,
    splice: bool,
    source: Option<RuleApplicationSource>,
    identity: Rule,
}

impl Reconstruction {
    // Only Subvalue::deliver reaches Boolean without scheduling tests.
    // Its admission proves two call nodes with positional single leaves.
    pub(super) fn compact_pattern(&self) -> Option<&Expr> {
        match self.work.as_slice() {
            [.., Work::Matched(rule), Work::Boolean] => Some(&rule.lhs),
            _ => None,
        }
    }

    pub(in crate::runtime::vm) fn selected_binding(
        &self,
        values: &[Expr],
    ) -> Option<(&Expr, &SymbolExprMap, usize)> {
        let Work::Matched(rule) = self.work.last()? else {
            return None;
        };
        is_system_symbol_name(values.last()?, "True").then_some((
            &rule.rhs,
            &self.bindings,
            self.base,
        ))
    }

    pub(in crate::runtime::vm) fn observes_memory(&self) -> bool {
        matches!(self.work.last(), Some(Work::Scan(scan))
            if matches!(scan.build, Some((name,_)) if super::super::guest::observes_memory(name)))
    }

    pub(in crate::runtime::vm) fn definitions(
        s: &mut Session,
        head: Expr,
        args: SharedArgs,
        base: usize,
        build: Option<(Symbol, Option<SharedArgs>)>,
    ) -> Self {
        Self::with_work(Work::Scan(Box::new(Scan::new(s, head, args, build))), base)
    }

    pub(super) fn scan(
        &mut self,
        s: &mut Session,
        mut scan: Box<Scan>,
        state: &mut Option<Box<super::super::machine::State>>,
        depth: usize,
        values: &mut Vec<Expr>,
        program: &Program,
        mut profile: Option<Turn<'_>>,
    ) -> Result<Step, EvalError> {
        let reuse = profile.is_none().then_some((program, &self.bindings));
        if let Some(next) = scan.next(s, profile.as_mut(), reuse) {
            let (rule, target) = match next {
                Next::Check(pair) => pair,
                Next::Bound(hit) => return hit.deliver(s, self, scan),
            };
            let matcher = if rule.revision == s.attribute_revision {
                rule.matcher
            } else {
                // A suspended earlier guard may have invalidated even a
                // captured upvalue. Recompile both halves at candidate entry.
                let guards = match &rule.matcher {
                    MatcherNode::DefinitionCondition(plan) => plan.guards.as_ref(),
                    _ => &[],
                };
                s.compile_down_value_matcher(&rule.lhs, guards)
            };
            if let Some(p) = &mut profile {
                p.matching(s, rule.source);
            }
            self.work.push(Work::Matched(Box::new(Matched {
                scan,
                lhs: rule.lhs,
                rhs: rule.rhs,
                splice: rule.splice,
                source: rule.source,
                identity: rule.identity,
            })));
            self.begin_compiled_match(matcher, target);
            return Ok(Step::Continue);
        }
        if let Some(p) = &mut profile {
            p.miss();
        }
        if let Some((name, restore)) = scan.build {
            let Expr::Call { args, .. } = scan.original else {
                return Err(error("missing prepared structural call"));
            };
            use super::super::guest::Built;
            return Ok(match s.finish_build(name, args, restore)? {
                Built::Return(value) => Step::Return(value),
                Built::Failed(value) => {
                    super::super::machine::settled::record(state, s, depth, self.base, &value);
                    Step::Return(value)
                }
                Built::Evaluate(expr) => Step::Evaluate(expr),
                Built::Release(args) => {
                    return super::super::machine::settled::release::resume(
                        state, s, depth, self.base, args,
                    );
                }
                Built::Library(owner, args) => {
                    // The guard already consumed the prepared operands.
                    // Start the driver here, without preparing them again.
                    #[cfg(test)]
                    {
                        self.origin = Some(owner);
                    }
                    self.work.push(Work::Start(owner, args));
                    Step::Continue
                }
            });
        }
        values.push(scan.original);
        Ok(Step::Continue)
    }

    // Keep the pending guard's lookup context out of the selected rule's
    // substitution and trace frame.
    #[inline(always)]
    pub(super) fn matched_definition(
        &mut self,
        s: &mut Session,
        matched: Matched,
        values: &mut Vec<Expr>,
        state: &mut Option<Box<super::super::machine::State>>,
        parents: &mut [super::super::frames::Frame],
        program: &Program,
        mut profile: Option<Turn<'_>>,
    ) -> Result<Step, EvalError> {
        let hit = is_system_symbol_name(&pop(values, self.base)?, "True");
        if let Some(p) = &mut profile {
            p.matched(matched.source, matched.identity, hit);
        }
        if !hit {
            if program.may_select {
                super::super::machine::settled::guards::missed(state, parents, program);
            }
            self.work.push(Work::Scan(matched.scan));
            return Ok(Step::Continue);
        }
        Ok(self.apply_matched_definition(s, matched, profile))
    }

    #[inline(never)]
    fn apply_matched_definition(
        &mut self,
        s: &mut Session,
        matched: Matched,
        mut profile: Option<Turn<'_>>,
    ) -> Step {
        // A selected definition consumes the prepared operands. Never
        // apply the original callable to its RHS or restore wrappers on it.
        self.application = None;
        let rhs = {
            let _source = profile
                .as_ref()
                .map(|_| profiling::expression_rebuild_source_symbol(matched.identity.symbol));
            substitute_rule_bindings_for_rhs(&matched.rhs, &self.bindings, matched.splice)
        };
        if let Some(source) = matched.source {
            s.push_rule_applied_trace(source, &matched.scan.original, &matched.lhs, &rhs);
        }
        self.option_scope =
            s.option_value_scope_for_definition(&matched.lhs, &matched.scan.original);
        self.work.push(Work::DefinitionResult);
        if let Some(p) = &mut profile {
            p.selected(
                s,
                matched.source,
                matched.identity,
                self.option_scope.is_some() || !expr_is_self_evaluating_atom(&rhs),
            );
        }
        Step::Evaluate(rhs)
    }

    pub(super) fn observe_condition(
        &self,
        state: &mut Option<Box<super::super::machine::State>>,
        parents: &mut [super::super::frames::Frame],
        program: &Program,
        expr: &Expr,
    ) {
        for work in self.work.iter().rev() {
            if let Work::Matched(_) = work {
                super::super::machine::settled::guards::begin(state, parents, program, expr);
                break;
            }
        }
    }

    pub(in crate::runtime::vm) fn return_slot(&self) -> Option<usize> {
        matches!(self.work.last(), Some(Work::DefinitionResult)).then_some(self.base)
    }
}

impl Matched {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        self.scan.visit_capacity(v);
    }
}

#[cfg(test)]
mod tests;
