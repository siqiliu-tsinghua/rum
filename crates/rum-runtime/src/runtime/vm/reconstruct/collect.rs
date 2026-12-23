use super::*;
use crate::runtime::tree_walkers::PostOrderPathTraversal;
use crate::runtime::vm::guest::unobserved;

#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Collect {
    ReadOptions(Symbol, SharedArgs),
    Configure(Symbol, SharedArgs),
    Walking(Walking),
}

/// A walking `Cases`-family scan that stays in its work slot: the phase
/// changes in place instead of moving the 320-byte scan out and back on
/// every turn. `candidate` is the raw expression the match was started on;
/// Position's path rides beside it. The layout keeps `size_of::<Work>()`
/// unchanged.
#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Walking {
    scan: Scan,
    candidate: Option<Expr>,
    path: usize,
    has_path: bool,
    phase: WalkingPhase,
}

#[derive(Clone, Copy, PartialEq, Eq, rum_derive::FrameRootTrace)]
enum WalkingPhase {
    Scan,
    Matched,
    Append,
}

#[derive(rum_derive::FrameRootTrace)]
enum ScanSpec {
    Pattern(Expr),
    Blank {
        pattern: Expr,
        prepared: matching::PreparedBlank,
    },
    Rule(RewriteRule),
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Scan {
    name: Symbol,
    walker: PostOrderPathTraversal,
    spec: ScanSpec,
    traversal: CasesTraversalConfig,
    results: Vec<Expr>,
    count: usize,
}

impl Collect {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Walking(walk) => {
                let scan = &walk.scan;
                scan.walker.vm_visit_capacity(v);
                v.visit_vm_capacity(scan.results.capacity(), size_of::<Expr>());
                if let ScanSpec::Rule(rule) = &scan.spec {
                    matching::visit_capacity(&rule.matcher, v);
                    v.visit_vm_capacity(rule.guards.len(), size_of::<Expr>());
                }
            }
            _ => (),
        }
    }
}

impl Reconstruction {
    pub(super) fn collection(
        &mut self,
        name: Symbol,
        args: SharedArgs,
        s: &mut Session,
        values: &mut Vec<Expr>,
    ) {
        let max = if matches!(name.name(), "Cases" | "Position" | "DeleteCases") {
            5
        } else {
            4
        };
        if args.len() == 1 {
            values.push(s.invalid_call(name.name(), &args));
        } else if !(2..=max).contains(&args.len()) {
            values.push(s.invalid_call_with_arg_range(name.name(), &args, 2, max));
        } else {
            let target = args[0].clone();
            let spec = args[1].clone();
            self.work
                .push(Work::Collect(Box::new(Collect::ReadOptions(name, args))));
            if name.is_system_name("Cases")
                && matches!(&spec, Expr::Call{head,..} if is_system_symbol_name(head,"Rule") || is_system_symbol_name(head,"RuleDelayed"))
            {
                self.work.push(Work::Eval(spec));
            } else {
                self.work.push(Work::Prepare(spec));
            }
            self.work.push(Work::Eval(target));
        }
    }

    pub(super) fn collect(
        &mut self,
        s: &mut Session,
        phase: Collect,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        match phase {
            Collect::ReadOptions(name, args) => {
                let options = args[2..].to_vec();
                self.work
                    .push(Work::Collect(Box::new(Collect::Configure(name, args))));
                self.work.extend(options.into_iter().rev().map(Work::Eval));
                match s.raw_option_value_for_symbol(None, &name, "Heads") {
                    Some((value, true)) => self.work.push(Work::Eval(value)),
                    Some((value, false)) => values.push(value),
                    None => values.push(boolean(matches!(name.name(), "Position" | "FreeQ"))),
                }
            }
            Collect::Configure(name, args) => {
                let options = take(values, self.base, args.len() - 2)?;
                let include_heads = is_system_symbol_name(&pop(values, self.base)?, "True");
                let spec = pop(values, self.base)?;
                let target = pop(values, self.base)?;
                let mut defaults = match name.name() {
                    "MemberQ" => CasesTraversalConfig::default_member_q(),
                    "FreeQ" => CasesTraversalConfig::default_free_q(),
                    "Position" => CasesTraversalConfig::default_position(),
                    _ => CasesTraversalConfig::default_cases(),
                };
                defaults.include_heads = include_heads;
                let traversal = if matches!(name.name(), "Count" | "FreeQ" | "MemberQ") {
                    match s.compile_traversal_without_limit_from_resolved_exprs(&options, defaults)
                    {
                        Ok(config) => config,
                        Err(e) => {
                            values.push(s.invalid_traversal_without_limit_call(
                                name.name(),
                                &args,
                                e,
                            ));
                            return Ok(());
                        }
                    }
                } else {
                    match s.compile_cases_traversal_from_resolved_exprs(&options, defaults) {
                        Ok(config) => config,
                        Err(e) => {
                            values.push(s.invalid_cases_traversal_call(name.name(), &args, e));
                            return Ok(());
                        }
                    }
                };
                if name.is_system_name("DeleteCases") {
                    self.work.push(Work::Delete(Box::new(VmDelete::new(
                        target, spec, traversal,
                    ))));
                    return Ok(());
                }
                let spec = if name.is_system_name("Cases") {
                    s.compile_cases_spec_from_resolved_expr(spec)
                } else {
                    CasesSpec::Pattern(spec)
                };
                let spec = match spec {
                    CasesSpec::Rule(rule) => ScanSpec::Rule(rule),
                    CasesSpec::Pattern(pattern) => {
                        match matching::PreparedBlank::new(s, &pattern) {
                            Some(prepared) => ScanSpec::Blank { pattern, prepared },
                            None => ScanSpec::Pattern(pattern),
                        }
                    }
                };
                self.work
                    .push(Work::Collect(Box::new(Collect::Walking(Walking {
                        scan: Scan {
                            name,
                            spec,
                            walker: PostOrderPathTraversal::new(target, traversal.include_heads, 0),
                            traversal,
                            results: Vec::new(),
                            count: 0,
                        },
                        candidate: None,
                        path: 0,
                        has_path: false,
                        phase: WalkingPhase::Scan,
                    }))));
            }
            Collect::Walking(_) => {
                return Err(error("resident collection left its work slot"));
            }
        }
        Ok(())
    }

    /// Advance a resident `Cases`-family walk one checked turn. The scan,
    /// candidate and path stay in the work slot; only the small phase tag
    /// changes. Work this turn schedules (the match test, an RHS Eval) is
    /// pushed after the slot borrow ends.
    pub(super) fn walk_collect<const TRACKED: bool>(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        program: &crate::runtime::vm::bytecode::Program,
        state: &mut Option<Box<crate::runtime::vm::machine::State>>,
        depth: usize,
    ) -> Result<(), EvalError> {
        use crate::runtime::vm::machine::settled::{self, collection};
        let first_test = self.work.len() + 1;
        enum Action {
            Continue,
            Match(MatcherNode, Expr),
            Eval(Expr),
            Finish,
        }
        let action = {
            let Some(Work::Collect(c)) = self.work.last_mut() else {
                return Err(error("expected a walking collection"));
            };
            let Collect::Walking(walk) = c.as_mut() else {
                return Err(error("expected a walking collection"));
            };
            match walk.phase {
                WalkingPhase::Scan => {
                    if walk.scan.traversal.limit_reached(walk.scan.count) {
                        Action::Finish
                    } else if let Some(node) = walk.scan.walker.next() {
                        if !walk.scan.traversal.levels.matches(node.level, node.depth) {
                            Action::Continue
                        } else if let Some(matched) = match &walk.scan.spec {
                            ScanSpec::Blank { prepared, .. } => prepared
                                .matches(&node.expr)
                                .and_then(|matched| unobserved(program, s).then_some(matched)),
                            ScanSpec::Pattern(_) | ScanSpec::Rule(_) => None,
                        } {
                            if matched {
                                walk.scan.count += 1;
                                match walk.scan.name.name() {
                                    "Position" => {
                                        let position = walk.scan.walker.position_expr(node.path);
                                        walk.scan.results.push(position);
                                    }
                                    "Cases" => {
                                        if TRACKED {
                                            collection::node(
                                                state,
                                                depth,
                                                &walk.scan.walker,
                                                node.path,
                                                walk.scan.results.len(),
                                                None,
                                            );
                                        }
                                        walk.scan.results.push(node.expr)
                                    }
                                    _ => (),
                                }
                            }
                            Action::Continue
                        } else {
                            let (plan, value) = match &walk.scan.spec {
                                ScanSpec::Pattern(p) | ScanSpec::Blank { pattern: p, .. } => (
                                    matching::compile_prepared_pattern(s, p),
                                    s.normalize_match_expr(&node.expr),
                                ),
                                ScanSpec::Rule(r) => {
                                    (r.matcher.clone(), s.normalize_match_expr(&node.expr))
                                }
                            };
                            if TRACKED {
                                collection::node(
                                    state,
                                    depth,
                                    &walk.scan.walker,
                                    node.path,
                                    walk.scan.results.len(),
                                    Some(first_test),
                                );
                            }
                            walk.candidate = Some(node.expr);
                            walk.path = node.path.unwrap_or(0);
                            walk.has_path = node.path.is_some();
                            walk.phase = WalkingPhase::Matched;
                            Action::Match(plan, value)
                        }
                    } else {
                        Action::Finish
                    }
                }
                WalkingPhase::Matched => {
                    let matched = is_system_symbol_name(&pop(values, self.base)?, "True");
                    if !matched {
                        walk.candidate = None;
                        walk.phase = WalkingPhase::Scan;
                        Action::Continue
                    } else {
                        walk.scan.count += 1;
                        if let ScanSpec::Rule(rule) = &walk.scan.spec {
                            if TRACKED {
                                collection::rhs(
                                    state,
                                    depth,
                                    values.len(),
                                    &rule.rhs,
                                    &self.bindings,
                                );
                            }
                            let rhs = substitute_rule_bindings_for_rhs(
                                &rule.rhs,
                                &self.bindings,
                                rule.rhs_may_splice_without_bindings,
                            );
                            walk.candidate = None;
                            walk.phase = WalkingPhase::Append;
                            Action::Eval(rhs)
                        } else {
                            match walk.scan.name.name() {
                                "Position" => walk.scan.results.push(
                                    walk.scan
                                        .walker
                                        .position_expr(walk.has_path.then_some(walk.path)),
                                ),
                                "Cases" => {
                                    if let Some(candidate) = walk.candidate.take() {
                                        if TRACKED {
                                            collection::node(
                                                state,
                                                depth,
                                                &walk.scan.walker,
                                                walk.has_path.then_some(walk.path),
                                                walk.scan.results.len(),
                                                None,
                                            );
                                        }
                                        walk.scan.results.push(candidate);
                                    }
                                }
                                _ => walk.candidate = None,
                            }
                            walk.phase = WalkingPhase::Scan;
                            Action::Continue
                        }
                    }
                }
                WalkingPhase::Append => {
                    let value = pop(values, self.base)?;
                    if TRACKED {
                        settled::child(state, values.len(), walk.scan.results.len());
                        settled::save_result(state, depth, values.len());
                    }
                    walk.scan.results.push(value);
                    walk.phase = WalkingPhase::Scan;
                    Action::Continue
                }
            }
        };
        match action {
            Action::Continue => (),
            Action::Match(plan, value) => self.begin_compiled_match(plan, value),
            Action::Eval(expr) => self.work.push(Work::Eval(expr)),
            Action::Finish => {
                let Some(Work::Collect(c)) = self.work.pop() else {
                    return Err(error("expected a walking collection"));
                };
                let Collect::Walking(walk) = *c else {
                    return Err(error("expected a walking collection"));
                };
                if TRACKED {
                    collection::finish(state, depth, values.len());
                }
                let scan = walk.scan;
                values.push(match scan.name.name() {
                    "Count" => Expr::integer(scan.count.into()),
                    "MemberQ" => boolean(scan.count != 0),
                    "FreeQ" => boolean(scan.count == 0),
                    _ => Expr::call(system_expr("List"), scan.results),
                });
            }
        }
        Ok(())
    }
}
