use super::*;
use crate::runtime::tree_walkers::PostOrderPathTraversal;

#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Collect {
    ReadOptions(Symbol, SharedArgs),
    Configure(Symbol, SharedArgs),
    Scan(Scan),
    Matched(Scan, Expr, Option<usize>),
    Append(Scan),
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Scan {
    name: Symbol,
    walker: PostOrderPathTraversal,
    spec: CasesSpec,
    traversal: CasesTraversalConfig,
    results: Vec<Expr>,
    count: usize,
}

impl Collect {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Scan(scan) | Self::Matched(scan, ..) | Self::Append(scan) => {
                scan.walker.vm_visit_capacity(v);
                v.visit_vm_capacity(scan.results.capacity(), size_of::<Expr>());
                if let CasesSpec::Rule(rule) = &scan.spec {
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
                .push(Work::Collect(Collect::ReadOptions(name, args)));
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
                    .push(Work::Collect(Collect::Configure(name, args)));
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
                    self.work
                        .push(Work::Delete(VmDelete::new(target, spec, traversal)));
                    return Ok(());
                }
                let spec = if name.is_system_name("Cases") {
                    s.compile_cases_spec_from_resolved_expr(spec)
                } else {
                    CasesSpec::Pattern(spec)
                };
                self.work.push(Work::Collect(Collect::Scan(Scan {
                    name,
                    spec,
                    walker: PostOrderPathTraversal::new(target, traversal.include_heads, 0),
                    traversal,
                    results: Vec::new(),
                    count: 0,
                })));
            }
            Collect::Scan(mut scan) => {
                if !scan.traversal.limit_reached(scan.count) {
                    if let Some(node) = scan.walker.next() {
                        if scan.traversal.levels.matches(node.level, node.depth) {
                            let (plan, candidate) = match &scan.spec {
                                CasesSpec::Pattern(p) => (
                                    super::matching::compile_prepared_pattern(s, p),
                                    s.normalize_match_expr(&node.expr),
                                ),
                                CasesSpec::Rule(r) => {
                                    (r.matcher.clone(), s.normalize_match_expr(&node.expr))
                                }
                            };
                            self.work
                                .push(Work::Collect(Collect::Matched(scan, node.expr, node.path)));
                            self.begin_compiled_match(plan, candidate);
                        } else {
                            self.work.push(Work::Collect(Collect::Scan(scan)));
                        }
                        return Ok(());
                    }
                }
                values.push(match scan.name.name() {
                    "Count" => Expr::integer(scan.count.into()),
                    "MemberQ" => boolean(scan.count != 0),
                    "FreeQ" => boolean(scan.count == 0),
                    _ => Expr::call(system_expr("List"), scan.results),
                });
            }
            Collect::Matched(mut scan, candidate, path) => {
                if is_system_symbol_name(&pop(values, self.base)?, "True") {
                    scan.count += 1;
                    if let CasesSpec::Rule(rule) = &scan.spec {
                        let rhs = substitute_rule_bindings_for_rhs(
                            &rule.rhs,
                            &self.bindings,
                            rule.rhs_may_splice_without_bindings,
                        );
                        self.work.push(Work::Collect(Collect::Append(scan)));
                        self.work.push(Work::Eval(rhs));
                        return Ok(());
                    }
                    match scan.name.name() {
                        "Position" => scan.results.push(scan.walker.position_expr(path)),
                        "Cases" => scan.results.push(candidate),
                        _ => (),
                    }
                }
                self.work.push(Work::Collect(Collect::Scan(scan)));
            }
            Collect::Append(mut scan) => {
                scan.results.push(pop(values, self.base)?);
                self.work.push(Work::Collect(Collect::Scan(scan)));
            }
        }
        Ok(())
    }
}
