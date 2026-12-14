//! Ordered definition lookup. Upvalues and direct Default entries are captured
//! on entry. Ordinary downvalues and subvalues are consulted at each new index.
use super::*;

#[derive(FrameRootTrace)]
struct Candidate {
    lhs: Expr,
    rhs: Expr,
    splice: bool,
    matcher: MatcherNode,
    revision: u64,
    source: Option<RuleApplicationSource>,
}

macro_rules! candidate {
    ($rule:expr, $source:expr) => {{
        let rule = $rule;
        Candidate {
            lhs: rule.lhs.clone(),
            rhs: rule.rhs.clone(),
            splice: rule.rhs_may_splice_without_bindings,
            matcher: rule.matcher.clone(),
            revision: rule.matcher_attribute_revision,
            source: $source,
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
                    prior.extend(
                        d.up_values
                            .iter()
                            .map(|r| (candidate!(r, Some(UpValue)), normalized.clone())),
                    );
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
                    for rule in definition.down_values.iter().filter(|r| r.lhs == key) {
                        prior.push((candidate!(rule, None), key.clone()));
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

    fn next(&mut self, s: &Session) -> Option<(Candidate, Expr)> {
        if let Some(pair) = self.prior.pop() {
            return Some(pair);
        }
        let index = self.index;
        self.index += 1;
        let rule = match self.table? {
            Table::Down(name) => {
                let rules = &s.definitions.get(&name)?.down_values;
                let mut rule = rules.get(index)?;
                while rule.lhs_is_ground && strip_hold_pattern(&rule.lhs) != &self.normalized {
                    rule = rules.get(self.index)?;
                    self.index += 1;
                }
                candidate!(rule, Some(RuleApplicationSource::DownValue))
            }
            Table::Sub(name) => candidate!(
                s.definitions.get(&name)?.sub_values.get(index)?,
                Some(RuleApplicationSource::SubValue)
            ),
        };
        Some((rule, self.normalized.clone()))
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

#[derive(FrameRootTrace)]
pub(super) struct Matched {
    scan: Box<Scan>,
    lhs: Expr,
    rhs: Expr,
    splice: bool,
    source: Option<RuleApplicationSource>,
}

impl Reconstruction {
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
        values: &mut Vec<Expr>,
    ) -> Result<Step, EvalError> {
        while let Some((rule, target)) = scan.next(s) {
            if !s.definition_lhs_could_match_candidate(&rule.lhs, &rule.matcher, &target) {
                continue;
            }
            if s.vm_nested_definition_miss(&rule.lhs, &rule.matcher, rule.revision, &target) {
                continue;
            }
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
            self.work.push(Work::Matched(Box::new(Matched {
                scan,
                lhs: rule.lhs,
                rhs: rule.rhs,
                splice: rule.splice,
                source: rule.source,
            })));
            self.begin_compiled_match(matcher, target);
            return Ok(Step::Continue);
        }
        if let Some((name, restore)) = scan.build {
            let Expr::Call { args, .. } = scan.original else {
                return Err(error("missing prepared structural call"));
            };
            use super::super::guest::Built;
            return Ok(match s.finish_build(name, args, restore)? {
                Built::Return(value) => Step::Return(value),
                Built::Evaluate(expr) => Step::Evaluate(expr),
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

    pub(super) fn matched_definition(
        &mut self,
        s: &mut Session,
        matched: Matched,
        values: &mut Vec<Expr>,
    ) -> Result<Step, EvalError> {
        if !is_system_symbol_name(&pop(values, self.base)?, "True") {
            self.work.push(Work::Scan(matched.scan));
            return Ok(Step::Continue);
        }
        // A selected definition consumes the prepared operands. Never
        // apply the original callable to its RHS or restore wrappers on it.
        self.application = None;
        let rhs = substitute_rule_bindings_for_rhs(&matched.rhs, &self.bindings, matched.splice);
        if let Some(source) = matched.source {
            s.push_rule_applied_trace(source, &matched.scan.original, &matched.lhs, &rhs);
        }
        self.option_scope =
            s.option_value_scope_for_definition(&matched.lhs, &matched.scan.original);
        self.work.push(Work::DefinitionResult);
        Ok(Step::Evaluate(rhs))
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
