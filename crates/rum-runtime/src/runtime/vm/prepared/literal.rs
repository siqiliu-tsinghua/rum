use super::*;
use crate::runtime::expr_is_self_evaluating_atom;
use crate::runtime::vm::{frames::Frame, machine::Machine};

impl Machine {
    /// Literal operands are already prepared. A symbol update can still
    /// produce a guest call, in which case its checked store parks on the VM.
    pub(in crate::runtime::vm) fn prepared_call(
        &mut self,
        s: &mut Session,
        call: Expr,
        mut profile: Option<Turn<'_>>,
    ) -> Result<(), EvalError> {
        let Expr::Call { head, args } = &call else {
            return Err(error("invalid prepared target instruction"));
        };
        let name = *expr_as_symbol(head).ok_or_else(|| error("invalid prepared target head"))?;
        if let ("Set", [lhs, rhs]) = (name.name(), args.as_ref()) {
            if expr_as_symbol(lhs).is_some_and(|sym| !sym.is_system())
                && !self.program.tracing
                && self.program.profile.is_none()
                && s.current_memory_limit.is_none()
                && s.resource_limits.evaluation_pass_limit > 1
                && crate::runtime::vm::guest::unobserved(&self.program, s)
            {
                #[cfg(test)]
                let observed = crate::runtime::vm::machine::probe::observing_turns();
                #[cfg(not(test))]
                let observed = false;
                if !observed {
                    if let Some(value) = direct_dynamic_symbol_atom(s, rhs) {
                        let result = match admitted_symbol(s, name)? {
                            Ok(_) => s.resume_set_with_rhs(lhs.clone(), value)?,
                            Err(denied) => denied,
                        };
                        return self.finish_prepared_call::<false>(s, &call, result);
                    }
                }
            }
        }
        let result = match (name.name(), args.as_ref()) {
            ("Rule" | "RuleDelayed", [lhs, rhs])
                if expr_is_self_evaluating_atom(lhs)
                    && (name.is_system_name("RuleDelayed")
                        || expr_is_self_evaluating_atom(rhs)) =>
            {
                match admitted_symbol(s, name)? {
                    Ok(_) => {
                        if let Some(p) = &mut profile {
                            p.builtin(s, End::Next, name, args.len());
                        }
                        self.values.push(call);
                        return Ok(());
                    }
                    Err(denied) => denied,
                }
            }
            ("Set", [lhs, rhs])
                if expr_as_symbol(lhs).is_some_and(|sym| !sym.is_system())
                    && literal_value(s, rhs) =>
            {
                match admitted_symbol(s, name)? {
                    Ok(_) => {
                        if let Some(p) = &mut profile {
                            p.builtin(s, End::Next, name, args.len());
                            p.rhs(s, End::Probe);
                        }
                        let value = rhs.clone();
                        if let Some(p) = &mut profile {
                            p.finish_probe();
                            p.phase(s, End::Next, Phase::SetFinish);
                        }
                        s.resume_set_with_rhs(lhs.clone(), value)?
                    }
                    Err(denied) => denied,
                }
            }
            ("Increment" | "Decrement" | "PreIncrement" | "PreDecrement", [lhs])
            | (
                "AddTo" | "SubtractFrom" | "TimesBy" | "DivideBy" | "ApplyTo" | "AppendTo"
                | "PrependTo",
                [lhs, _],
            ) if !s.vm_trace_passes()
                && expr_as_symbol(lhs).is_some_and(|sym| !sym.is_system())
                && args.get(1).is_none_or(expr_is_self_evaluating_atom) =>
            {
                match admitted_symbol(s, name)? {
                    Err(denied) => denied,
                    Ok(_) => {
                        if let Some(p) = &mut profile {
                            p.builtin(s, End::Next, name, args.len());
                        }
                        match s.vm_held_update(name, args, None)? {
                            Err(value) => value,
                            Ok((store, update)) => {
                                let operation = match &update {
                                    Expr::Call { head, args } => {
                                        expr_as_symbol(head).map(|s| (*s, args))
                                    }
                                    _ => None,
                                };
                                let value = match operation {
                                    Some((head, args))
                                        if head.is_system_name("Plus")
                                            && args.iter().all(|e| {
                                                matches!(e, Expr::Atom(Atom::Integer(_)))
                                            }) =>
                                    {
                                        dispatch(s, head, args.clone())?
                                    }
                                    Some((head, _))
                                        if head.is_system_name("List")
                                            && (literal_value(s, &update)
                                                || s.cached_expr_is_evaluation_stable(&update)) =>
                                    {
                                        update
                                    }
                                    _ => {
                                        #[cfg(test)]
                                        let listener = s.vm_event_key(name);
                                        let frame = Prepared {
                                            #[cfg(test)]
                                            listener,
                                            apply: None,
                                            base: self.values.len(),
                                            work: vec![Work::StoreUpdate(Box::new(store))],
                                            original: Some(call),
                                        };
                                        self.push_frame(Frame::Prepared(Box::new(frame)));
                                        #[cfg(test)]
                                        if let Some(key) = listener {
                                            s.vm_issue_key(
                                                key,
                                                super::super::oracle::Event::ChildIssue(&update),
                                            )?;
                                        }
                                        return self.push_expression(s, update, false);
                                    }
                                };
                                store.commit(s, value)?
                            }
                        }
                    }
                }
            }
            _ => {
                let mut frame = Prepared::new(s, name, args.clone(), self.values.len());
                frame.original = Some(call);
                self.push_frame(Frame::Prepared(Box::new(frame)));
                return Ok(());
            }
        };
        self.finish_prepared_call::<false>(s, &call, result)
    }

    pub(in crate::runtime::vm) fn finish_prepared_call<const TRACKED: bool>(
        &mut self,
        s: &mut Session,
        call: &Expr,
        result: Expr,
    ) -> Result<(), EvalError> {
        if !s.vm_trace_passes()
            // List results go through finish_call: the ordinary stability
            // check also supplies the proof consumed by incremental AppendTo.
            && expr_is_self_evaluating_atom(&result)
            && self
                .completing_pass()
                .is_none_or(|passes| passes < s.resource_limits.evaluation_pass_limit)
        {
            self.values.push(result);
            return Ok(());
        }
        self.finish_call::<TRACKED>(s, call, result)
    }
}

/// A dynamic own-value binding whose stored value is a self-evaluating atom
/// resolves to that atom without guest code or a prepared frame.
fn direct_dynamic_symbol_atom(s: &Session, rhs: &Expr) -> Option<Expr> {
    let name = expr_as_symbol(rhs)?;
    if name.is_system() || s.vm_loads_stub(name) || s.definitions.get(name).is_some() {
        return None;
    }
    let value = s.dynamic_own_value_binding(name)??;
    expr_is_self_evaluating_atom(&value).then_some(value)
}

pub(in crate::runtime::vm) fn literal_value(s: &mut Session, value: &Expr) -> bool {
    if expr_is_self_evaluating_atom(value) {
        return true;
    }
    if matches!(value, Expr::Atom(_)) {
        return false;
    }
    let list = Symbol::system("List");
    let head = Expr::Atom(Atom::Symbol(list));
    matches!(call_items_with_head(value, &head), Some(items) if items.iter().all(expr_is_self_evaluating_atom))
        && s.attribute_set_for_symbol(&list) == crate::runtime::default_system_attribute_set(&list)
        && s.symbol_is_atom_evaluation_stable(&list)
        && !s.definitions.contains_key(&list)
        && s.builtin_dispatch_spec_for_symbol(&list).is_none()
}
