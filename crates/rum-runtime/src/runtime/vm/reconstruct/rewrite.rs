//! A rule scan finishes at the current node before descent. Rebuild consumes
//! only the completed children of that call. The final evaluation (including
//! a delayed RHS) runs as bytecode after the traversal.
//!
//! ReplaceAt plans once. At and StoreAt use the same value position in
//! the current expression, including after an earlier edit changed a head.
use super::*;

mod origins;
mod resident;
mod scan;
#[cfg(test)]
mod scan_work;

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Rewrite {
    domain: resident::Domain,
    source: RuleApplicationSource,
    rules: Vec<RewriteRule>,
    levels: Option<CasesLevelSpec>,
    heads: bool,
    limit: usize,
    plan: scan::Plan,
    completed: Vec<(Expr, bool)>,
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Task {
    AtPositions(SharedArgs),
    ListLimit(SharedArgs),
    Rules(SharedArgs),
    Options(Expr, SharedArgs, usize),
    Visit(Expr, usize),
    Scan(Expr, usize, usize),
    Matched(Expr, usize, usize),
    Build(Expr, Vec<bool>),
    At(Expr, usize),
    StoreAt(Expr, usize),
    EvaluateResult(Expr, Expr, Expr),
    Append,
    Finish,
    Again(Expr, usize),
}

impl Rewrite {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.rules.capacity(), size_of::<RewriteRule>());
        for r in &self.rules {
            matching::visit_capacity(&r.matcher, v);
            v.visit_vm_capacity(r.guards.len(), size_of::<Expr>());
        }
        v.visit_vm_capacity(self.completed.capacity(), size_of::<(Expr, bool)>());
        self.plan.visit_capacity(v);
    }
}

impl Task {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        if let Self::Build(_, mask) = self {
            v.visit_vm_capacity(mask.capacity(), size_of::<bool>());
        }
    }
}

impl Reconstruction {
    fn task(&mut self, task: Task) {
        self.work.push(Work::Rewrite(task));
    }

    pub(super) fn start_rewrite(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        use RuleApplicationSource as Source;
        let n = name.name();
        let source = match n {
            "Replace" => Source::Replace,
            "ReplaceList" => Source::ReplaceList,
            "ReplaceAll" => Source::ReplaceAll,
            "ReplaceAllUnheld" => Source::ReplaceAllUnheld,
            "ReplaceRepeated" => Source::ReplaceRepeated,
            "ReplaceAt" => Source::ReplaceAt,
            _ => return Err(error("unknown rewrite operation")),
        };
        let a = args.as_ref();
        match (n, a) {
            ("ReplaceList", [rule]) => {
                values.push(Session::vm_replace_list_operator(rule.clone()));
                return Ok(());
            }
            ("ReplaceAt", [rule, pos]) => {
                values.push(Session::vm_replace_at_operator(rule.clone(), pos.clone()));
                return Ok(());
            }
            (_, [_]) if n != "ReplaceAt" => {
                values.push(s.invalid_call(n, a));
                return Ok(());
            }
            ("Replace", [_, _, tail @ ..]) if Session::vm_replace_options(tail).is_some() => (),
            ("Replace", _) => {
                values.push(s.invalid_call_with_arg_range(n, a, 2, 3));
                return Ok(());
            }
            ("ReplaceList", [_, _] | [_, _, _]) | ("ReplaceAt", [_, _, _]) => (),
            ("ReplaceList", _) => {
                values.push(s.invalid_call_with_arg_range(n, a, 1, 3));
                return Ok(());
            }
            ("ReplaceAt", _) => {
                values.push(s.invalid_call_with_arg_range(n, a, 2, 3));
                return Ok(());
            }
            ("ReplaceRepeated", [_, _, opt]) if Session::vm_repeated_option(opt) => (),
            (_, [_, _]) => (),
            _ => {
                values.push(s.invalid_call_with_exact_arg_count(n, a, 2));
                return Ok(());
            }
        }
        self.rewrite = Some(Box::new(Rewrite {
            domain: resident::Domain::for_head(&name),
            source,
            rules: Vec::new(),
            levels: None,
            heads: true,
            limit: usize::MAX,
            plan: scan::Plan::Linear,
            completed: Vec::new(),
        }));
        let target = a[0].clone();
        if n == "ReplaceAt" || (n == "ReplaceList" && a.len() == 3) {
            let arg = a[2].clone();
            self.task(if n == "ReplaceAt" {
                Task::AtPositions(args)
            } else {
                Task::ListLimit(args)
            });
            self.work.push(Work::Eval(arg));
        } else {
            let rules = args[1].clone();
            self.task(Task::Rules(args));
            self.work.push(Work::Eval(rules));
        }
        self.work.push(Work::Eval(target));
        Ok(())
    }

    pub(super) fn rewrite_step(
        &mut self,
        s: &mut Session,
        task: Task,
        values: &mut Vec<Expr>,
        program: &super::super::bytecode::Program,
    ) -> Result<(), EvalError> {
        use RuleApplicationSource as Source;
        let r = self
            .rewrite
            .as_mut()
            .ok_or_else(|| error("missing rewrite plan"))?;
        match task {
            Task::AtPositions(args) | Task::ListLimit(args) => {
                let spec = pop(values, self.base)?;
                let target = values
                    .last()
                    .ok_or_else(|| error("missing rewrite target"))?;
                if r.source == Source::ReplaceAt {
                    let Some(paths) = Session::replace_at_positions(s, target, &spec)? else {
                        pop(values, self.base)?;
                        values.push(s.invalid_call_with_arg_form("ReplaceAt",&args,"expected an exact part specification or list of exact part specifications as the third argument"));
                        return Ok(());
                    };
                    r.plan = scan::Plan::Positions(paths);
                } else if let Some(limit) = Session::vm_replace_list_limit(&spec) {
                    r.limit = limit.unwrap_or(usize::MAX);
                } else {
                    pop(values, self.base)?;
                    values.push(s.invalid_call_with_arg_form("ReplaceList",&args,"expected a non-negative integer or Infinity as the optional third argument"));
                    return Ok(());
                }
                let rules = args[1].clone();
                self.task(Task::Rules(args));
                self.work.push(Work::Eval(rules));
            }
            Task::Rules(args) => {
                let syntax = pop(values, self.base)?;
                let target = pop(values, self.base)?;
                let Some(rules) = s.compile_rewrite_rules_for_matching(&syntax) else {
                    // The all/repeated forms report the resolved target and
                    // original rule input. The other forms retain their full
                    // original argument vector (including positions/options).
                    let (name, resolved) = match r.source {
                        Source::ReplaceAll => ("ReplaceAll", true),
                        Source::ReplaceAllUnheld => ("ReplaceAllUnheld", true),
                        Source::ReplaceRepeated => ("ReplaceRepeated", true),
                        Source::ReplaceAt => ("ReplaceAt", false),
                        Source::ReplaceList => ("ReplaceList", false),
                        Source::Replace => ("Replace", false),
                        _ => return Err(error("invalid rewrite operation")),
                    };
                    let operands;
                    let report = if resolved {
                        operands = [target, args[1].clone()];
                        operands.as_slice()
                    } else {
                        args.as_ref()
                    };
                    values.push(s.invalid_call_with_arg_form(
                        name,
                        report,
                        "expected a rule or list of rules as the second argument",
                    ));
                    return Ok(());
                };
                r.rules = rules;
                match r.source {
                    Source::ReplaceAt => self.task(Task::At(target, 0)),
                    Source::ReplaceList => self.task(Task::Scan(target, 0, 0)),
                    Source::ReplaceRepeated => {
                        r.limit = s.resource_limits.replace_repeated_limit;
                        if let Some(opt) = args.get(2) {
                            let opt = opt.clone();
                            self.task(Task::Options(target, args, 0));
                            self.work.push(Work::Eval(opt));
                        } else {
                            self.repeat(target, 0)?;
                        }
                    }
                    Source::Replace => {
                        let (level, opts) = Session::vm_replace_options(&args[2..])
                            .ok_or_else(|| error("invalid Replace options"))?;
                        self.task(Task::Options(target, args, opts.len()));
                        if let Some(level) = level {
                            self.work.push(Work::Eval(level));
                        }
                        self.work.extend(opts.into_iter().rev().map(Work::Eval));
                        match s.raw_option_value_for_symbol(
                            None,
                            &Symbol::system("Replace"),
                            "Heads",
                        ) {
                            Some((expr, true)) => self.work.push(Work::Eval(expr)),
                            Some((expr, false)) => values.push(expr),
                            None => values.push(boolean(false)),
                        }
                    }
                    _ => {
                        self.task(Task::Finish);
                        self.task(Task::Visit(target, 0));
                    }
                }
            }
            Task::Options(target, args, n) => {
                if r.source == Source::ReplaceRepeated {
                    let Some(limit) = s.vm_repeated_limit(&pop(values, self.base)?) else {
                        values.push(s.invalid_call_with_arg_form(
                            "ReplaceRepeated",
                            &args,
                            "expected MaxIterations -> Automatic, Infinity, or a positive integer",
                        ));
                        return Ok(());
                    };
                    r.limit = limit;
                    self.repeat(target, 0)?;
                } else {
                    let levels = if args.len() - 2 > n {
                        parse_standard_level_spec(&pop(values, self.base)?)
                    } else {
                        Some(CasesLevelSpec::exact(0))
                    };
                    let opts = take(values, self.base, n)?;
                    let mut heads = is_system_symbol_name(&pop(values, self.base)?, "True");
                    for opt in opts {
                        let Some(h) = parse_heads_option_with_default(&opt, heads) else {
                            values.push(s.invalid_call_with_arg_form(
                                "Replace",
                                &args,
                                "expected Heads -> True/False as a trailing option",
                            ));
                            return Ok(());
                        };
                        heads = h;
                    }
                    let Some(levels) = levels else {
                        values.push(s.invalid_call_with_arg_form(
                            "Replace",
                            &args,
                            "expected a standard levelspec as the optional third argument",
                        ));
                        return Ok(());
                    };
                    r.levels = Some(levels);
                    r.heads = heads;
                    r.qualify_resident(s, program, &target, &args);
                    self.task(Task::Finish);
                    self.task(Task::Visit(target, 0));
                }
            }
            Task::Visit(expr, level) => {
                if r.finish_resident_unchanged(s, program, &expr, level) {
                    r.completed.push((expr, false));
                    #[cfg(test)]
                    {
                        s.rewrite_rebuilds_elided += 1;
                        resident::note_shortcut();
                    }
                    return Ok(());
                }
                if level == 0 {
                    r.prepare_scan(s, program, &expr);
                }
                if r.levels.is_none_or(|spec| {
                    // Depth is always positive, so -depth cannot match a
                    // range starting at zero or above. Keep visiting every
                    // child for the ordinary VM polls and budget checks.
                    let depth = if spec.min < 0 {
                        Session::vm_replace_depth(&expr, r.heads)
                    } else {
                        1
                    };
                    spec.matches(level, depth)
                }) {
                    self.task(Task::Scan(expr, level, 0));
                } else {
                    self.children(s, expr, level)?;
                }
            }
            Task::Scan(expr, level, index) => {
                let index = if index == 0 {
                    match r.first_rule(s, program, &expr) {
                        Ok(first) => first,
                        Err((pending, err)) => {
                            self.task(Task::Scan(expr, level, pending));
                            return Err(err);
                        }
                    }
                } else {
                    index
                };
                if r.source == Source::ReplaceList
                    && (r.completed.len() >= r.limit || index >= r.rules.len())
                {
                    values.push(Expr::call(
                        system_expr("List"),
                        std::mem::take(&mut r.completed)
                            .into_iter()
                            .map(|x| x.0)
                            .collect(),
                    ));
                } else if let Some(rule) = r.rules.get(index) {
                    let candidate = s.normalize_match_expr(&expr);
                    if r.source != Source::ReplaceList
                        && !s.definition_lhs_could_match_candidate(
                            &rule.lhs,
                            &rule.matcher,
                            &candidate,
                        )
                    {
                        self.task(Task::Scan(expr, level, index + 1));
                        return Ok(());
                    }
                    let node = rule.matcher.clone();
                    let all = r.source == Source::ReplaceList;
                    self.task(Task::Matched(expr, level, index));
                    self.begin_compiled_match(node, candidate);
                    if all {
                        self.collection = Some(Default::default());
                    }
                } else if r.source == Source::ReplaceAt {
                    r.completed.push((expr, false));
                } else {
                    self.children(s, expr, level)?;
                }
            }
            Task::Matched(expr, level, index) => {
                let matched = is_system_symbol_name(&pop(values, self.base)?, "True");
                if let Some(mut collection) = self.collection.take() {
                    let rule = &r.rules[index];
                    collection
                        .answers
                        .truncate(r.limit.saturating_sub(r.completed.len()));
                    let lhs = rule.lhs.clone();
                    let rhs: Vec<_> = collection
                        .answers
                        .into_iter()
                        .map(|bindings| {
                            substitute_rule_bindings_for_rhs(
                                &rule.rhs,
                                &bindings,
                                rule.rhs_may_splice_without_bindings,
                            )
                        })
                        .collect();
                    self.task(Task::Scan(expr.clone(), level, index + 1));
                    for rhs in rhs.into_iter().rev() {
                        self.task(Task::EvaluateResult(expr.clone(), lhs.clone(), rhs));
                    }
                } else if matched {
                    let rule = &r.rules[index];
                    let rhs = substitute_rule_bindings_for_rhs(
                        &rule.rhs,
                        &self.bindings,
                        rule.rhs_may_splice_without_bindings,
                    );
                    s.push_rule_applied_trace(r.source, &expr, &rule.lhs, &rhs);
                    r.completed.push((rhs, true));
                } else {
                    self.task(Task::Scan(expr, level, index + 1));
                }
            }
            Task::EvaluateResult(expr, lhs, rhs) => {
                s.push_rule_applied_trace(r.source, &expr, &lhs, &rhs);
                self.task(Task::Append);
                self.work.push(Work::Eval(rhs));
            }
            Task::Append => {
                r.completed.push((pop(values, self.base)?, true));
            }
            Task::Build(original, mask) => {
                let elided = r.build(s, original, mask)?;
                #[cfg(test)]
                if elided {
                    s.rewrite_rebuilds_elided += 1;
                }
                #[cfg(not(test))]
                let _ = elided;
            }
            Task::At(expr, i) => {
                if let Some(path) = r.plan.position(i) {
                    if let Some(part) = Session::replace_at_part(s, &expr, path)? {
                        self.task(Task::StoreAt(expr, i));
                        self.task(Task::Scan(part, 0, 0));
                    } else {
                        self.task(Task::At(expr, i + 1));
                    }
                } else {
                    values.push(expr);
                }
            }
            Task::StoreAt(expr, i) => {
                let (part, changed) = r
                    .completed
                    .pop()
                    .ok_or_else(|| error("missing replacement at path"))?;
                let expr = if changed {
                    let path = r
                        .plan
                        .position(i)
                        .ok_or_else(|| error("missing rewrite path"))?;
                    Session::store_replace_at_part(s, expr, path, part)?
                } else {
                    expr
                };
                self.task(Task::At(expr, i + 1));
            }
            Task::Finish => {
                // Release the index before any guest evaluation, including
                // the result evaluation between ReplaceRepeated rounds.
                r.plan = scan::Plan::Linear;
                let (expr, _) = r
                    .completed
                    .pop()
                    .ok_or_else(|| error("missing rebuilt expression"))?;
                self.work.push(Work::Eval(expr));
            }
            Task::Again(before, i) => {
                let next = pop(values, self.base)?;
                if next == before {
                    values.push(next);
                } else if i + 1 >= r.limit {
                    return Err(EvalError::IterationLimitExceeded { limit: r.limit });
                } else {
                    self.repeat(next, i + 1)?;
                }
            }
        }
        Ok(())
    }

    fn repeat(&mut self, target: Expr, i: usize) -> Result<(), EvalError> {
        if self.rewrite.as_ref().is_some_and(|r| r.limit == 0) {
            return Err(EvalError::IterationLimitExceeded { limit: 0 });
        }
        self.task(Task::Again(target.clone(), i));
        self.task(Task::Finish);
        self.task(Task::Visit(target, 0));
        Ok(())
    }

    fn children(&mut self, s: &mut Session, expr: Expr, level: usize) -> Result<(), EvalError> {
        let r = self
            .rewrite
            .as_mut()
            .ok_or_else(|| error("missing rewrite descent"))?;
        let Expr::Call { head, args } = &expr else {
            r.completed.push((expr, false));
            return Ok(());
        };
        let hold = if r.source == RuleApplicationSource::ReplaceAllUnheld {
            s.replace_all_unheld_hold_attribute_for_head(head)
        } else {
            HoldAttribute::None
        };
        let mask: Vec<_> = (0..args.len()).map(|i| !hold.holds_argument(i)).collect();
        let association = r.source == RuleApplicationSource::Replace
            && is_system_symbol_name(head, "Association");
        let visit_head = r.heads;
        // One build item plus a visit for every selected child and the head.
        // Reserve the capacity the pushes would reach by doubling, so a
        // parked cursor keeps the charge of the push-by-push path without
        // its reallocation copies.
        let additional =
            1 + mask.iter().filter(|selected| **selected).count() + usize::from(visit_head);
        if let Some(capacity) = pushed_capacity(self.work.len(), self.work.capacity(), additional) {
            if capacity > self.work.capacity() {
                self.work.reserve_exact(capacity - self.work.len());
            }
        }
        #[cfg(test)]
        let reserved_capacity = self.work.capacity();
        self.work
            .push(Work::Rewrite(Task::Build(expr.clone(), mask.clone())));
        for (item, selected) in args.iter().zip(mask).rev() {
            if selected {
                let child = if association {
                    association_value(item).unwrap_or(item)
                } else {
                    item
                };
                self.task(Task::Visit(child.clone(), level + 1));
            }
        }
        if visit_head {
            self.task(Task::Visit(head.as_ref().clone(), level + 1));
        }
        #[cfg(test)]
        if self.work.capacity() != reserved_capacity {
            super::probe::note();
        }
        Ok(())
    }
}

fn association_value(entry: &Expr) -> Option<&Expr> {
    let [_, value] = call_items_with_head(entry, &system_expr("Rule"))? else {
        return None;
    };
    Some(value)
}

impl Rewrite {
    fn build(&mut self, s: &Session, original: Expr, mask: Vec<bool>) -> Result<bool, EvalError> {
        let Expr::Call { head, args } = &original else {
            return Err(error("invalid pending rebuild"));
        };
        let count = usize::from(self.heads) + mask.iter().filter(|v| **v).count();
        let base = self
            .completed
            .len()
            .checked_sub(count)
            .ok_or_else(|| error("missing rewrite children"))?;
        // Every staged child is unchanged, so the rebuilt expression is the
        // original: drop the suffix without splitting and re-cloning it.
        if self.completed[base..].iter().all(|(_, edit)| !edit) {
            self.completed.truncate(base);
            self.completed.push((original, false));
            return Ok(true);
        }
        let mut children = self.completed.split_off(base).into_iter();
        let mut next = || {
            children
                .next()
                .ok_or_else(|| error("incomplete rewrite child list"))
        };
        let association = self.source == RuleApplicationSource::Replace
            && is_system_symbol_name(head, "Association");
        let (head, mut changed) = if self.heads {
            next()?
        } else {
            (head.as_ref().clone(), false)
        };
        let mut rebuilt = Vec::with_capacity(args.len());
        for (item, selected) in args.iter().zip(mask) {
            if !selected {
                rebuilt.push(item.clone());
                continue;
            }
            let (value, edit) = next()?;
            changed |= edit;
            if association && association_value(item).is_some() {
                let Expr::Call { args, .. } = item else {
                    return Err(error("invalid association rule"));
                };
                rebuilt.push(Expr::call(
                    system_expr("Rule"),
                    vec![args[0].clone(), value],
                ));
            } else if edit {
                s.append_changed_rewrite_argument(&head, &mut rebuilt, value);
            } else {
                rebuilt.push(value);
            }
        }
        let expr = if changed {
            Expr::call(head, rebuilt)
        } else {
            original
        };
        self.completed.push((expr, changed));
        Ok(false)
    }
}

/// `RawVec`'s minimum nonzero capacity for a `Work`-sized element.
const MIN_WORK_CAPACITY: usize = if std::mem::size_of::<Work>() == 1 {
    8
} else if std::mem::size_of::<Work>() <= 1024 {
    4
} else {
    1
};

/// The capacity a sequence of pushes reaches from `(len, capacity)`: each
/// growth doubles, with a minimum of `MIN_WORK_CAPACITY`. A single
/// reservation must land on exactly this value so a parked cursor charges
/// what the push-by-push path would.
fn pushed_capacity(len: usize, capacity: usize, additional: usize) -> Option<usize> {
    let required = len.checked_add(additional)?;
    if required <= capacity {
        return Some(capacity);
    }
    let mut capacity = if capacity == 0 {
        MIN_WORK_CAPACITY
    } else {
        capacity.checked_mul(2)?
    };
    while capacity < required {
        capacity = capacity.checked_mul(2)?;
    }
    Some(capacity)
}

#[cfg(test)]
mod depth;

#[cfg(test)]
mod reservation_tests {
    use super::*;

    #[test]
    fn the_reserved_capacity_matches_repeated_pushes() {
        for (capacity, additional) in [
            (0, 1),
            (0, 3),
            (0, 4),
            (0, 5),
            (0, 100),
            (3, 1),
            (3, 2),
            (8, 9),
            (16, 1),
            (16, 17),
        ] {
            let mut items: Vec<Work> = Vec::with_capacity(capacity);
            for _ in 0..capacity {
                items.push(Work::Boolean);
            }
            let simulated =
                pushed_capacity(items.len(), items.capacity(), additional).expect("capacity");
            for _ in 0..additional {
                items.push(Work::Boolean);
            }
            assert_eq!(items.capacity(), simulated, "{capacity} + {additional}");
        }
    }
}

#[cfg(test)]
#[path = "rewrite/tests/semantics.rs"]
mod semantics;
