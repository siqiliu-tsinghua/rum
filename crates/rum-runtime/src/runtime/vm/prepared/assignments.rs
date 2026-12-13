use super::*;

impl Prepared {
    pub(super) fn definition(
        &mut self,
        op: Symbol,
        args: &SharedArgs,
        tag: Option<Symbol>,
        lhs: &Expr,
        rhs: Option<&Expr>,
    ) {
        self.work.push(Work::Commit(op, args.clone(), tag));
        self.work.push(Work::Visit(lhs.clone(), Visit::Definition));
        if let Some(rhs) = rhs {
            let mode = if op.name().ends_with("Delayed") {
                Visit::Literal
            } else {
                Visit::Eval
            };
            self.work.push(Work::Visit(rhs.clone(), mode));
        }
    }

    fn assign(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        lhs: Expr,
        rhs: Expr,
    ) -> Result<(), EvalError> {
        let set = Symbol::system("Set");
        if let Some(sym) = expr_as_symbol(&lhs) {
            if sym.is_system()
                && !sym.is_system_name("$AssertFunction")
                && (sym.name().starts_with('$') || !s.vm_build_target(*sym))
            {
                return Err(error("unsupported system Set target"));
            }
            values.push(s.resume_set_with_rhs(lhs, rhs)?);
        } else if let Some((kind, target)) = s.normalize_value_table_target_expr(&lhs) {
            self.table_step(
                crate::runtime::definitions::VmValueTable::start(s, kind, target, rhs),
                values,
            );
        } else if s.normalize_options_target_expr(&lhs).is_some() {
            values.push(s.resume_set_with_rhs(lhs, rhs)?);
        } else if let Some(items) = call_items_with_head(&lhs, &system_expr("List")) {
            let Expr::Call { args, .. } = &rhs else {
                return Err(error("invalid destructuring shape"));
            };
            self.work.push(Work::Visit(rhs.clone(), Visit::Literal));
            for (leaf, value) in items.iter().zip(args.iter()).rev() {
                self.work.push(Work::Discard);
                self.work.push(Work::Assign(leaf.clone(), value.clone()));
            }
        } else if let Expr::Call { head, args } = &lhs {
            let part = part_target(s, &lhs);
            let owner = part.map(|p| p.0).or_else(|| expr_as_symbol(head).copied());
            let assoc = owner.is_some_and(|sym| s.association_lvalue_current(&sym).is_some())
                && !args.is_empty();
            if let Some(owner) = owner.filter(|_| assoc || part.is_some()) {
                if assoc && !s.ensure_symbol_not_protected_for_write("Set", &owner) {
                    values.push(rhs);
                } else {
                    let selectors = part.map_or(args.as_ref(), |p| p.1);
                    let route = match (assoc, part) {
                        (true, Some(_)) => Selection::AssociationPart,
                        (true, None) => Selection::AssociationCall,
                        (false, _) if expr_as_symbol(&args[0]).is_some() => {
                            Selection::PositionalPart
                        }
                        (false, _) => return Err(error("unsupported positional Part owner")),
                    };
                    self.work
                        .push(Work::SetPart(owner, selectors.to_vec().into(), route, rhs));
                    self.selectors(selectors);
                }
            } else {
                if expr_as_symbol(head).is_some_and(|h| h.is_system() && !s.vm_build_target(*h))
                    && !is_system_symbol_name(head, "MessageName")
                    && !is_system_symbol_name(head, "Default")
                {
                    return Err(error("unsupported special Set target"));
                }
                values.push(rhs);
                self.work
                    .push(Work::Commit(set, SharedArgs::default(), None));
                self.work.push(Work::Visit(lhs, Visit::Definition));
            }
        } else {
            return Err(error("unsupported Set target"));
        }
        Ok(())
    }

    fn table_step(
        &mut self,
        step: crate::runtime::definitions::VmTableStep,
        values: &mut Vec<Expr>,
    ) {
        use crate::runtime::definitions::VmTableStep;
        match step {
            VmTableStep::Done(value) => values.push(value),
            VmTableStep::Entry(state, lhs) => {
                self.work.push(Work::TableEntry(state));
                self.work.push(Work::Visit(lhs, Visit::Definition));
            }
        }
    }

    pub(super) fn association(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        name: Symbol,
        args: &SharedArgs,
        lhs: &Expr,
    ) -> Result<(), EvalError> {
        if let Some(result) = association_stage(s, name, args, AssociationStage::Validate)? {
            values.push(result);
        } else if let Some((owner, selectors)) = part_target(s, lhs) {
            self.work.push(Work::AssociationPart(
                name,
                args.clone(),
                owner,
                selectors.len(),
            ));
            self.selectors(selectors);
        } else {
            self.work.push(Work::ReadAssociation(name, args.clone()));
            self.work.push(Work::Visit(lhs.clone(), Visit::Definition));
        }
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        work: Work,
    ) -> Result<Step, EvalError> {
        match work {
            Work::Set(lhs) => {
                let rhs = pop(values, self.base)?;
                if !crate::runtime::definitions::list_destructuring_shapes_match(&lhs, &rhs) {
                    s.push_message(
                        "Set",
                        "shape",
                        format!("Lists {lhs} and {rhs} are not the same shape."),
                    );
                    values.push(rhs);
                } else {
                    self.assign(s, values, lhs, rhs)?;
                }
            }
            Work::Assign(lhs, rhs) => self.assign(s, values, lhs, rhs)?,
            Work::TableEntry(state) => {
                let lhs = pop(values, self.base)?;
                self.table_step(state.resume(s, lhs)?, values);
            }
            Work::Commit(op, args, tag) => {
                let lhs = pop(values, self.base)?;
                if matches!(
                    op.name(),
                    "TagSet" | "TagSetDelayed" | "UpSet" | "UpSetDelayed"
                ) && matches!(lhs, Expr::Call { .. })
                    && !super::super::guest::supported_upvalue_target(s, &lhs)
                {
                    return Err(error("unsupported upvalue target"));
                }
                if op.is_system_name("SetDelayed")
                    && !super::super::guest::supported_definition(s, &lhs)
                {
                    return Err(error("unsupported delayed definition pattern"));
                }
                let remove = matches!(op.name(), "Unset" | "TagUnset");
                let rhs = if remove {
                    None
                } else {
                    Some(pop(values, self.base)?)
                };
                values.push(s.vm_commit_definition(op, args, tag, lhs, rhs)?);
            }
            Work::FinishRule(name, rhs) => {
                let lhs = pop(values, self.base)?;
                if name.is_system_name("RuleDelayed") {
                    values.push(Expr::call(system_expr("RuleDelayed"), vec![lhs, rhs]));
                } else {
                    self.work.push(Work::RuleValue(lhs));
                    self.eval(rhs);
                }
            }
            Work::RuleValue(lhs) => {
                let rhs = pop(values, self.base)?;
                values.push(Expr::call(system_expr("Rule"), vec![lhs, rhs]));
            }
            Work::NormalizeRules(original) => {
                let value = pop(values, self.base)?;
                let rules = s.normalize_rewrite_rule_exprs_from_resolved(&value);
                values.push(s.resume_normalize_rules_after_rule_exprs(original, rules)?);
            }
            Work::SetPart(owner, raw, route, rhs) => {
                let selectors = take(values, self.base, raw.len())?;
                let result = if matches!(route, Selection::AssociationCall) {
                    s.finish_association_set_function_lvalue(owner, &raw, selectors, rhs)?
                } else {
                    let selectors = EvaluatedPartSelectors::from_evaluated(selectors);
                    if matches!(route, Selection::AssociationPart) {
                        let direct = matches!(raw.as_ref(), [key] if matches!(call_items_with_head(key,&system_expr("Key")), Some([_])));
                        s.finish_association_set_part_lvalue(owner, direct, selectors, rhs)?
                    } else {
                        s.finish_positional_part_assignment(owner, selectors, rhs)?
                    }
                };
                values.push(result);
            }
            Work::Update(name, args, part) => {
                let part = match part {
                    Some((sym, n)) => Some((
                        sym,
                        EvaluatedPartSelectors::from_evaluated(take(values, self.base, n)?),
                    )),
                    None => None,
                };
                match s.vm_held_update(name, &args, part)? {
                    Ok((store, expr)) => {
                        self.work.push(Work::StoreUpdate(store));
                        return Ok(Step::Evaluate(expr));
                    }
                    Err(result) => values.push(result),
                }
            }
            Work::StoreUpdate(store) => {
                let value = pop(values, self.base)?;
                values.push(store.commit(s, value)?);
            }
            Work::AssociationPart(name, args, owner, count) => {
                let selectors =
                    EvaluatedPartSelectors::from_evaluated(take(values, self.base, count)?);
                values.push(
                    association_stage(s, name, &args, AssociationStage::Part(owner, selectors))?
                        .ok_or_else(|| error("missing association Part result"))?,
                );
            }
            Work::ReadAssociation(name, args) => {
                let lhs = pop(values, self.base)?;
                let prepared = s.vm_prepared_definition(lhs.clone());
                if let Some(result) = association_stage(
                    s,
                    name,
                    &args,
                    AssociationStage::BeforeRead(prepared.clone()),
                )? {
                    values.push(result);
                } else {
                    let Expr::Call { head, args: items } = lhs else {
                        return Err(error("unsupported association read target"));
                    };
                    let owner = expr_as_symbol(&head)
                        .filter(|h| !h.is_system())
                        .ok_or_else(|| error("unsupported association read head"))?;
                    let body = super::super::guest::user_rule(s, *owner, &items)?;
                    self.work.push(Work::StoreAssociation(name, args, prepared));
                    // The outer arguments are already prepared. Only a selected
                    // definition body enters the guest again.
                    if let Some(body) = body {
                        return Ok(Step::Evaluate(body));
                    }
                    values.push(Expr::call_shared(head, items));
                }
            }
            Work::StoreAssociation(name, args, prepared) => {
                let value = pop(values, self.base)?;
                values.push(
                    association_stage(s, name, &args, AssociationStage::Store(prepared, value))?
                        .ok_or_else(|| error("missing association store result"))?,
                );
            }
            _ => return Err(error("invalid prepared target action")),
        }
        Ok(Step::Continue)
    }
}
