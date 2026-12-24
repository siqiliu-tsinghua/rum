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
        mut profile: Option<Turn<'_>>,
    ) -> Result<(), EvalError> {
        // Each of these shapes has a terminal, non-evaluating Set branch.
        // In particular $Path, $Packages and $ContextPath are session fields,
        // not ownvalues. Do not send arbitrary calls to resume_set_with_rhs.
        if expr_as_symbol(&lhs).is_some()
            || s.normalize_options_target_expr(&lhs).is_some()
            || s.normalize_syntax_information_target_expr(&lhs).is_some()
        {
            values.push(s.resume_set_with_rhs(lhs, rhs)?);
        } else if let Some((kind, target)) = s.normalize_value_table_target_expr(&lhs) {
            self.table_step(
                crate::runtime::definitions::VmValueTable::start(s, kind, target, rhs),
                values,
            );
        } else if let Some(items) = {
            if let Some(p) = &mut profile {
                p.attempt(s, Phase::SetTryListDestructuring);
            }
            let result = call_items_with_head(&lhs, &system_expr("List"));
            if let Some(p) = &mut profile {
                p.applicable(self.work.len(), result.is_some());
            }
            result
        } {
            let Expr::Call { args, .. } = &rhs else {
                return Err(error("invalid destructuring shape"));
            };
            self.work.push(Work::Visit(rhs.clone(), Visit::Literal));
            for (leaf, value) in items.iter().zip(args.iter()).rev() {
                self.work.push(Work::Discard);
                self.work.push(Work::Assign(leaf.clone(), value.clone()));
            }
        } else if let Some((owner, selectors, route)) = {
            if let Some(p) = &mut profile {
                p.attempt(s, Phase::SetTryAssociationLvalue);
            }
            let result = selection(s, &lhs)?;
            if let Some(p) = &mut profile {
                p.applicable(
                    self.work.len(),
                    matches!(
                        result,
                        Some((_, _, Selection::Part(Some(_)) | Selection::AssociationCall))
                    ),
                );
            }
            result
        } {
            if !matches!(route, Selection::Part(None))
                && !s.ensure_symbol_not_protected_for_write("Set", &owner)
            {
                values.push(rhs);
            } else {
                self.work
                    .push(Work::SetPart(owner, selectors.to_vec().into(), route, rhs));
                self.selectors(selectors);
            }
        } else if let Some(parts) = call_items_with_head(&lhs, &system_expr("Part")) {
            // No valid owner + selector pair. Do not issue a selector or
            // fall through to a definition of the protected Part head.
            let detail = match parts.first() {
                None => "expected Part assignment to have a symbol owner and at least one selector"
                    .to_string(),
                Some(owner) if expr_as_symbol(owner).is_none() => {
                    format!("expected Part assignment owner to be a symbol, got {owner}")
                }
                Some(_) => "expected Part assignment to have at least one selector".to_string(),
            };
            s.push_message("Set", "argform", detail);
            values.push(rhs);
        } else {
            if let Some(p) = &mut profile {
                p.phase(s, End::Work(self.work.len()), Phase::SetPrepareLhs);
            }
            values.push(rhs);
            self.work.push(Work::Commit(
                Symbol::system("Set"),
                SharedArgs::default(),
                None,
            ));
            self.work.push(Work::Visit(lhs, Visit::Definition));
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

    #[cfg(test)]
    pub(super) fn finish(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        work: Work,
    ) -> Result<Step, EvalError> {
        self.finish_turn(s, values, work, None, None)
    }

    pub(super) fn finish_turn(
        &mut self,
        s: &mut Session,
        values: &mut Vec<Expr>,
        work: Work,
        mut profile: Option<Turn<'_>>,
        updates: Option<super::super::machine::settled::HeldUpdate<'_>>,
    ) -> Result<Step, EvalError> {
        // Detect a missing *or extra* answer before any write, not at
        // Prepared's final return, by which point the store is visible.
        // A destructuring sibling lives in Work::Assign, not on this stack.
        let expected = match &work {
            Work::Assign(..) | Work::Update(_, _, None) => 0,
            Work::Commit(op, ..) if !matches!(op.name(), "Unset" | "TagUnset") => 2,
            Work::SetPart(_, raw, ..) => raw.len(),
            Work::Update(_, _, Some((_, n))) | Work::AssociationPart(_, _, _, n) => *n,
            _ => 1,
        };
        if values.len().checked_sub(self.base) != Some(expected) {
            return Err(error("invalid prepared assignment result slots"));
        }
        match work {
            Work::Set(lhs) => {
                let rhs = pop(values, self.base)?;
                if let Some(p) = &mut profile {
                    p.phase(s, End::Work(self.work.len()), Phase::SetFinish);
                }
                if !crate::runtime::definitions::list_destructuring_shapes_match(&lhs, &rhs) {
                    s.push_message(
                        "Set",
                        "shape",
                        format!("Lists {lhs} and {rhs} are not the same shape."),
                    );
                    values.push(rhs);
                } else {
                    self.assign(s, values, lhs, rhs, profile)?;
                }
            }
            Work::Assign(lhs, rhs) => self.assign(s, values, lhs, rhs, profile)?,
            Work::TableEntry(state) => {
                let lhs = pop(values, self.base)?;
                self.table_step(state.resume(s, lhs)?, values);
            }
            Work::Commit(op, args, tag) => {
                let lhs = pop(values, self.base)?;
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
                let result = match route {
                    Selection::AssociationCall => {
                        if !s.ensure_symbol_not_protected_for_write("Set", &owner)
                            || s.removed_symbols.contains(&owner)
                        {
                            rhs
                        } else {
                            s.finish_association_set_function_lvalue(owner, &raw, selectors, rhs)?
                        }
                    }
                    Selection::Part(admission) => s.finish_part_assignment(
                        owner,
                        admission,
                        EvaluatedPartSelectors::from_evaluated(selectors),
                        rhs,
                    )?,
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
                        if !store.needs_read()
                            && !s.vm_trace_passes()
                            && super::literal::literal_value(s, &expr)
                        {
                            values.push(store.commit(s, expr)?);
                        } else {
                            if !store.needs_read() {
                                if let Some(proof) = updates {
                                    proof.evaluate(self.base, store.operation(), &expr);
                                }
                            }
                            self.work.push(Work::StoreUpdate(Box::new(store)));
                            return Ok(Step::Evaluate(expr));
                        }
                    }
                    Err(result) => values.push(result),
                }
            }
            Work::StoreUpdate(store) => {
                let value = pop(values, self.base)?;
                if store.needs_read() {
                    match (*store).after_read(s, value, &[])? {
                        Ok((store, update)) => {
                            if let Some(proof) = updates {
                                proof.evaluate(self.base, store.operation(), &update);
                            }
                            self.work.push(Work::StoreUpdate(Box::new(store)));
                            return Ok(Step::Evaluate(update));
                        }
                        Err(refusal) => {
                            if let Some(proof) = updates {
                                proof.finish(self.base, true);
                            }
                            values.push(refusal);
                        }
                    }
                } else {
                    let alternative = (*store).commit_alternative(s, &value)?;
                    if let Some(proof) = updates {
                        proof.finish(self.base, alternative.is_some());
                    }
                    values.push(alternative.unwrap_or(value));
                }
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
                let identity = if let Some(plan) = &self.apply {
                    plan.check(s)?;
                    s.normalize_definition_identity_for_matching(&lhs, plan.attrs)
                } else {
                    lhs.clone()
                };
                let prepared = s.vm_prepared_definition(identity);
                if let Some(result) = association_stage(
                    s,
                    name,
                    &args,
                    AssociationStage::BeforeRead(prepared.clone()),
                )? {
                    self.apply = None;
                    values.push(result);
                } else {
                    // The outer call is ready, NOT raw syntax. The machine
                    // consumes its captured application at this child issue.
                    self.work
                        .push(Work::StoreAssociation(name, args, Box::new(prepared)));
                    return Ok(Step::Evaluate(lhs));
                }
            }
            Work::StoreAssociation(name, args, prepared) => {
                let value = pop(values, self.base)?;
                values.push(
                    association_stage(s, name, &args, AssociationStage::Store(*prepared, value))?
                        .ok_or_else(|| error("missing association store result"))?,
                );
            }
            _ => return Err(error("invalid prepared target action")),
        }
        Ok(Step::Continue)
    }
}

/// A Part can name an association by string; a positional Part requires a
/// literal symbol. In either case capture the owner, not the current value.
fn selection<'a>(
    s: &Session,
    lhs: &'a Expr,
) -> Result<Option<(Symbol, &'a [Expr], Selection)>, EvalError> {
    let Expr::Call { head, args } = lhs else {
        return Ok(None);
    };
    if is_system_symbol_name(head, "Part") {
        let Some((owner, selectors)) = part_target(s, lhs) else {
            return Ok(None);
        };
        let named = expr_as_symbol(&args[0]).is_none();
        let admission = s.admit_association_part(&owner, named, selectors)?;
        if named && admission.is_none() {
            return Ok(None);
        }
        return Ok(Some((owner, selectors, Selection::Part(admission))));
    }
    let Some(&owner) = expr_as_symbol(head) else {
        return Ok(None);
    };
    Ok(
        (!args.is_empty() && s.association_lvalue_current(&owner)?.is_some()).then_some((
            owner,
            args,
            Selection::AssociationCall,
        )),
    )
}

#[cfg(test)]
mod tests;
