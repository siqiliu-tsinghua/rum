use super::*;
use crate::runtime::debug_tools::{normalize_reap_patterns, record_sown_value};
use crate::runtime::kernel_data::control_data::VmExceptions;

/// Structural matching finishes synchronously. A guard or predicate is a
/// separate bytecode expression. Its caller retains the candidate and cursor.
pub(in crate::runtime) fn pattern(
    s: &mut Session,
    p: &Expr,
    v: &Expr,
) -> Result<(Expr, SymbolExprMap), EvalError> {
    let (structural, test) = match p {
        Expr::Call { head, args }
            if (is_system_symbol_name(head, "PatternTest")
                || is_system_symbol_name(head, "Condition"))
                && args.len() == 2 =>
        {
            (
                &args[0],
                Some((is_system_symbol_name(head, "Condition"), &args[1])),
            )
        }
        _ => (p, None),
    };
    if test.is_none() && trivial_blank(structural) {
        return Ok((system_expr("True"), SymbolExprMap::default()));
    }
    let mut pending = vec![structural];
    while let Some(expr) = pending.pop() {
        if let Expr::Call { head, args } = expr {
            if !expr_as_symbol(head).is_some_and(|h| {
                !h.is_system()
                    || matches!(
                        h.name(),
                        "List"
                            | "Exception"
                            | "Blank"
                            | "Pattern"
                            | "Association"
                            | "Rule"
                            | "HoldPattern"
                            | "Alternatives"
                    )
            }) {
                return Err(error("unsupported guest pattern inside a structural match"));
            }
            pending.extend(args.iter());
        }
    }
    let matched = s.match_expr_owned(structural.clone(), v.clone(), Default::default())?;
    let predicate = match (matched.matched, test) {
        (false, _) => system_expr("False"),
        (true, None) => system_expr("True"),
        (true, Some((true, guard))) => {
            substitute_rule_bindings_for_rhs(guard, &matched.bindings, true)
        }
        (true, Some((false, f))) => Expr::call(f.clone(), vec![v.clone()]),
    };
    Ok((predicate, matched.bindings))
}

fn trivial_blank(pattern: &Expr) -> bool {
    let Expr::Call { head, args } = pattern else {
        return false;
    };
    args.is_empty()
        && expr_as_symbol(head)
            .is_some_and(|name| name.is_system_name("Blank") && name.identity().is_none())
}

pub(super) fn start(
    s: &mut Session,
    name: Symbol,
    args: SharedArgs,
    program: &crate::runtime::vm::bytecode::Program,
) -> Result<Next, EvalError> {
    match (name.name(), args.as_ref()) {
        ("Catch", [body, ..]) if args.len() <= 3 => Ok(Next::Eval(
            body.clone(),
            Phase::Catch(args.get(1).cloned(), args.get(2).cloned()),
        )),
        ("Catch", _) => Ok(Next::Return(
            s.invalid_call_with_arg_range("Catch", &args, 1, 3),
        )),
        ("CatchExceptions", _) => VmExceptions::start(s, &args),
        ("Reap", [body, ..]) if args.len() <= 3 => {
            let (patterns, pattern_list_form) = normalize_reap_patterns(args.get(1));
            s.push_accounted_reap_scope(ReapScope {
                buckets_by_pattern: vec![Default::default(); patterns.len()],
                patterns,
                pattern_list_form,
                handler: args.get(2).cloned(),
            });
            Ok(Next::Eval(body.clone(), Phase::Reap))
        }
        ("Reap", _) => Ok(Next::Return(
            s.invalid_call_with_arg_range("Reap", &args, 1, 3),
        )),
        ("Sow", [value] | [value, _]) => {
            let trivial = crate::runtime::vm::guest::unobserved(program, s) && {
                #[cfg(test)]
                {
                    !crate::runtime::vm::machine::probe::observing_turns()
                }
                #[cfg(not(test))]
                {
                    true
                }
            };
            Sow {
                value: value.clone(),
                tag: args.get(1).cloned().unwrap_or_else(|| system_expr("None")),
                scope: 0,
                pattern: 0,
                matched: Vec::new(),
                trivial_blank: trivial,
            }
            .advance(s, None)
        }
        ("Sow", _) => Ok(Next::Return(Expr::call_with_shared_args(
            system_expr("Sow"),
            args,
        ))),
        _ => Err(error("invalid scope matcher")),
    }
}

pub(super) fn resume(s: &mut Session, phase: Phase, result: Outcome) -> Result<Next, EvalError> {
    match phase {
        Phase::Catch(form, handler) => match result {
            Err(e @ (EvalError::Thrown { .. } | EvalError::ThrownBypassingCatch { .. })) => {
                match form {
                    None => caught(e, handler, true),
                    Some(expr) => {
                        let form = strip_hold_pattern(&expr);
                        if matches!(form,Expr::Call{head,..} if matcher_pattern_head(head).is_some_and(|h| h!=MatcherPatternHead::OptionsPattern))
                        {
                            catch_form(s, e, handler, s.normalize_match_expr(form))
                        } else {
                            Ok(Next::Eval(
                                form.clone(),
                                Phase::CatchForm(Box::new(e), handler),
                            ))
                        }
                    }
                }
            }
            other => other.map(Next::Return),
        },
        Phase::CatchForm(e, handler) => {
            let form = s.normalize_match_expr(&result?);
            catch_form(s, *e, handler, form)
        }
        Phase::CatchMatch(e, handler) => {
            caught(*e, handler, is_system_symbol_name(&result?, "True"))
        }
        Phase::Exceptions(cursor) => (*cursor).resume(s, result),
        Phase::Sow(cursor) => (*cursor).advance(s, Some(result?)),
        Phase::Reap => {
            let scope = s
                .pop_accounted_reap_scope()
                .ok_or_else(|| error("missing VM Reap scope"))?;
            let value = result?;
            let mut groups = Vec::new();
            for group in scope.buckets_by_pattern {
                let items = group
                    .buckets
                    .into_iter()
                    .map(|b| {
                        let values = Expr::call(system_expr("List"), b.values);
                        match &scope.handler {
                            Some(handler) => Expr::call(handler.clone(), vec![b.tag, values]),
                            None => values,
                        }
                    })
                    .collect();
                groups.push(Expr::call(system_expr("List"), items));
            }
            let rendered = if scope.pattern_list_form {
                Expr::call(system_expr("List"), groups)
            } else {
                groups
                    .pop()
                    .unwrap_or_else(|| Expr::call(system_expr("List"), vec![]))
            };
            // Run combiners in group order before the outer Reap returns.
            if scope.handler.is_some() {
                Ok(Next::Eval(rendered, Phase::ReapGroups(value)))
            } else {
                Ok(Next::Return(Expr::call(
                    system_expr("List"),
                    vec![value, rendered],
                )))
            }
        }
        Phase::ReapGroups(value) => Ok(Next::Return(Expr::call(
            system_expr("List"),
            vec![value, result?],
        ))),
        _ => Err(error("invalid matcher return")),
    }
}

fn catch_form(
    s: &mut Session,
    e: EvalError,
    handler: Option<Expr>,
    form: Expr,
) -> Result<Next, EvalError> {
    let (EvalError::Thrown { tag, .. } | EvalError::ThrownBypassingCatch { tag, .. }) = &e else {
        return Err(e);
    };
    let (test, _) = pattern(s, &form, tag)?;
    Ok(Next::Eval(test, Phase::CatchMatch(Box::new(e), handler)))
}
fn caught(e: EvalError, handler: Option<Expr>, matched: bool) -> Result<Next, EvalError> {
    if !matched {
        return Err(e);
    }
    match e {
        EvalError::Thrown { value, tag, .. } => match handler {
            Some(f) => Ok(Next::Eval(Expr::call(f, vec![value, tag]), Phase::Tail)),
            None => Ok(Next::Return(value)),
        },
        EvalError::ThrownBypassingCatch {
            value,
            tag,
            explicit_tag,
            ..
        } => Err(EvalError::Thrown {
            value,
            tag,
            explicit_tag,
        }),
        e => Err(e),
    }
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Sow {
    value: Expr,
    tag: Expr,
    scope: usize,
    pattern: usize,
    matched: Vec<(usize, usize)>,
    trivial_blank: bool,
}
impl Sow {
    fn advance(mut self, s: &mut Session, answer: Option<Expr>) -> Result<Next, EvalError> {
        if let Some(answer) = answer {
            if is_system_symbol_name(&answer, "True") {
                self.matched.push((self.scope, self.pattern));
            }
            self.pattern += 1;
        }
        while let Some(scope) = s.reap_scopes.get(self.scope) {
            if let Some(p) = scope.patterns.get(self.pattern).cloned() {
                if self.trivial_blank && trivial_blank(&p) {
                    self.matched.push((self.scope, self.pattern));
                    self.pattern += 1;
                    continue;
                }
                let (test, _) = pattern(s, &p, &self.tag)?;
                return Ok(Next::Eval(test, Phase::Sow(Box::new(self))));
            }
            self.scope += 1;
            self.pattern = 0;
        }
        for (i, j) in self.matched {
            let added = record_sown_value(
                &mut s.reap_scopes[i].buckets_by_pattern[j],
                self.tag.clone(),
                self.value.clone(),
            );
            if s.current_memory_limit.is_some() {
                s.charge_reap_occurrence(&self.value);
                if added {
                    s.charge_reap_occurrence(&self.tag);
                }
            }
        }
        Ok(Next::Return(self.value))
    }
}

impl Sow {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        visit_vec(v, &self.matched);
    }
}
