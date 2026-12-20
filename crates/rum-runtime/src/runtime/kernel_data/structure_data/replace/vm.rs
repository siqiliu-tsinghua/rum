//! Position preparation, rule-major matching, and reverse guard selection
//! return to distinct phases. The last rebuild is a pure plan application.
use super::guarded_plan::*;
use super::parsing::*;
use super::plan::*;
use super::*;

#[derive(rum_derive::FrameRootTrace)]
enum Phase {
    Scan,
    Prepared,
    Candidate(Expr, usize, usize),
    Matched(Expr, usize, usize),
    Select(usize, usize, PathClaims),
    Guard(usize, usize, PathClaims),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Part {
    tree: Expr,
    rules: Vec<ReplacePartRule>,
    targets: Vec<GuardedReplacePartTarget>,
    rule: usize,
    spec: usize,
    guarded: bool,
    phase: Phase,
}

pub(in crate::runtime) enum Step {
    Done(Expr),
    Continue(Box<Part>),
    Prepare(Expr, Box<Part>),
    Match(Expr, Expr, Box<Part>),
    Guard(Expr, Option<OptionValueScope>, Box<Part>),
}

impl Part {
    pub(in crate::runtime) fn start(s: &mut Session, args: &SharedArgs) -> Result<Step, EvalError> {
        if !(2..=3).contains(&args.len()) {
            return Ok(Step::Done(s.invalid_call_with_arg_range(
                "ReplacePart",
                args,
                2,
                3,
            )));
        }
        let heads = if let Some(opt) = args.get(2) {
            let Some(h) = parse_replace_part_heads_option(opt) else {
                return Ok(Step::Done(s.invalid_call_with_arg_form(
                    "ReplacePart",
                    args,
                    "expected a Heads -> True/False option as the third argument",
                )));
            };
            h
        } else {
            ReplacePartHeadsMode::Automatic
        };
        let rules = match parse_replace_part_rules(&args[1], heads) {
            Ok(Some(rules)) => rules,
            r => {
                if let Err(span) = r {
                    s.push_message("ReplacePart","span",format!("{span} is not a valid Span specification for ReplacePart; expected a valid Part Span with integer, All, or UpTo endpoints and a nonzero integer step."));
                }
                return Ok(Step::Done(Expr::call_with_shared_args(
                    system_expr("ReplacePart"),
                    args.clone(),
                )));
            }
        };
        let guarded = rules.iter().any(|r| !r.guards.is_empty());
        Ok(Step::Continue(Box::new(Self {
            tree: args[0].clone(),
            rules,
            targets: Vec::new(),
            rule: 0,
            spec: 0,
            guarded,
            phase: Phase::Scan,
        })))
    }

    pub(in crate::runtime) fn advance(
        mut self: Box<Self>,
        s: &mut Session,
        answer: Option<Expr>,
        bindings: &mut SymbolExprMap,
    ) -> Result<Step, EvalError> {
        let missing = || EvalError::VmError("missing ReplacePart callback result".into());
        match std::mem::replace(&mut self.phase, Phase::Scan) {
            Phase::Scan => {
                if !self.guarded && self.spec == 0 {
                    let mut plan = ReplacePlanNode::default();
                    while let Some(rule) = self
                        .rules
                        .get(self.rule)
                        .filter(|r| replace_part_rule_is_merge_safe(r))
                    {
                        merge_replace_part_rule_into_plan(&self.tree, &mut plan, rule);
                        self.rule += 1;
                    }
                    if plan.action.is_some() || !plan.children.is_empty() {
                        self.tree = s.apply_replace_plan_owned(self.tree, plan)?;
                    }
                }
                let Some(rule) = self.rules.get(self.rule) else {
                    if !self.guarded {
                        return Ok(Step::Done(self.tree));
                    }
                    let claims = prepare_guarded_selection(&mut self.targets);
                    self.phase = Phase::Select(self.targets.len(), 0, claims);
                    return Ok(Step::Continue(self));
                };
                match rule.position_specs.get(self.spec) {
                    None => {
                        if !self.guarded {
                            let plan = build_guarded_replace_plan_from_targets(
                                std::mem::take(&mut self.targets),
                                &self.rules,
                            );
                            self.tree = s.apply_replace_plan_owned(self.tree, plan)?;
                        }
                        self.rule += 1;
                        self.spec = 0;
                    }
                    Some(ReplacePartPositionSpec::Exact(selectors)) => {
                        if self.guarded {
                            append_guarded_replace_part_exact_targets(
                                &self.tree,
                                selectors,
                                rule.heads,
                                self.rule,
                                &mut self.targets,
                            );
                        } else {
                            for path in collect_exact_paths_for_position_spec(
                                &self.tree, selectors, rule.heads,
                            ) {
                                self.targets.push(GuardedReplacePartTarget {
                                    path,
                                    rule_index: self.rule,
                                    bindings: SymbolExprMap::default(),
                                    option_scope: None,
                                    state: GuardedReplacePartTargetState::Accepted,
                                });
                            }
                        }
                        self.spec += 1;
                    }
                    Some(ReplacePartPositionSpec::Pattern(raw)) => {
                        let raw = raw.clone();
                        self.phase = Phase::Prepared;
                        return Ok(Step::Prepare(raw, self));
                    }
                }
            }
            Phase::Prepared => {
                let pattern = wrap_replace_part_pattern_position(answer.ok_or_else(missing)?);
                let heads =
                    replace_part_pattern_includes_heads(&pattern, self.rules[self.rule].heads);
                let range = if self.guarded {
                    append_guarded_replace_part_pattern_candidates(
                        &self.tree,
                        heads,
                        self.rule,
                        &mut self.targets,
                    )
                } else {
                    let start = self.targets.len();
                    self.targets.extend(
                        collect_replace_part_candidate_paths(&self.tree, heads)
                            .into_iter()
                            .map(|path| GuardedReplacePartTarget {
                                path,
                                bindings: SymbolExprMap::default(),
                                rule_index: self.rule,
                                option_scope: None,
                                state: GuardedReplacePartTargetState::PatternCandidate,
                            }),
                    );
                    start..self.targets.len()
                };
                self.phase = Phase::Candidate(pattern, range.start, range.end);
            }
            Phase::Candidate(pattern, i, end) => {
                if i == end {
                    self.spec += 1;
                } else {
                    let position = replace_part_position_expr(&self.targets[i].path);
                    self.phase = Phase::Matched(pattern.clone(), i, end);
                    return Ok(Step::Match(pattern, position, self));
                }
            }
            Phase::Matched(pattern, i, end) => {
                if is_system_symbol_name(&answer.ok_or_else(missing)?, "True") {
                    if self.guarded {
                        let position = replace_part_position_expr(&self.targets[i].path);
                        let scope = s.option_value_scope_for_definition(&pattern, &position);
                        activate_guarded_replace_part_pattern_target(
                            &mut self.targets,
                            i,
                            std::mem::take(bindings),
                            scope,
                        );
                    } else {
                        self.targets[i].state = GuardedReplacePartTargetState::Accepted;
                        self.targets[i].bindings = std::mem::take(bindings);
                    }
                } else {
                    self.targets[i].state = GuardedReplacePartTargetState::Inactive;
                }
                self.phase = Phase::Candidate(pattern, i + 1, end);
            }
            Phase::Select(0, _, _) => {
                let plan = build_guarded_replace_plan_from_targets(self.targets, &self.rules);
                return s.apply_replace_plan_owned(self.tree, plan).map(Step::Done);
            }
            Phase::Select(remaining, guard, mut claims) => {
                let i = remaining - 1;
                let target = &self.targets[i];
                if guard == 0 && path_claimed(&claims, &self.targets, i) {
                    self.targets[i].state = GuardedReplacePartTargetState::Inactive;
                    self.phase = Phase::Select(i, 0, claims);
                } else if let Some(expr) = self.rules[target.rule_index].guards.get(guard) {
                    let expr = substitute_bindings(expr, &target.bindings);
                    self.phase = Phase::Guard(remaining, guard, claims);
                    return Ok(Step::Guard(expr, target.option_scope.clone(), self));
                } else {
                    claim_path(&mut claims, i);
                    self.targets[i].state = GuardedReplacePartTargetState::Accepted;
                    self.phase = Phase::Select(i, 0, claims);
                }
            }
            Phase::Guard(rem, i, claims) => {
                if is_system_symbol_name(&answer.ok_or_else(missing)?, "True") {
                    self.phase = Phase::Select(rem, i + 1, claims);
                } else {
                    self.targets[rem - 1].state = GuardedReplacePartTargetState::Inactive;
                    self.phase = Phase::Select(rem - 1, 0, claims);
                }
            }
        }
        Ok(Step::Continue(self))
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.rules.capacity(), size_of::<ReplacePartRule>());
        if let Phase::Select(_, _, Some(claims)) | Phase::Guard(_, _, Some(claims)) = &self.phase {
            let (slots, claimed) = claims.as_ref();
            v.visit_vm_capacity(1, std::mem::size_of_val(claims.as_ref()));
            v.visit_vm_capacity(slots.capacity(), size_of::<usize>());
            v.visit_vm_capacity(claimed.capacity(), size_of::<bool>());
        }
        v.visit_vm_capacity(
            self.targets.capacity(),
            size_of::<GuardedReplacePartTarget>(),
        );
        for r in &self.rules {
            v.visit_vm_capacity(
                r.position_specs.capacity(),
                size_of::<ReplacePartPositionSpec>(),
            );
            v.visit_vm_capacity(r.guards.len(), size_of::<Expr>());
            for spec in &r.position_specs {
                if let ReplacePartPositionSpec::Exact(parts) = spec {
                    v.visit_vm_capacity(parts.capacity(), size_of::<PartSelector>());
                }
            }
        }
        for target in &self.targets {
            if let Some(scope) = &target.option_scope {
                v.visit_vm_capacity(
                    scope.explicit().capacity(),
                    size_of::<crate::runtime::options::SymbolOptionEntry>(),
                );
            }
            v.visit_vm_capacity(target.path.capacity(), size_of::<isize>());
            v.visit_vm_capacity(target.bindings.capacity(), size_of::<(Symbol, Expr)>());
        }
    }
}

#[cfg(test)]
mod tests;
