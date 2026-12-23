use super::super::profile::{Rule, Turn};
use super::*;
use crate::runtime::{
    RuleApplicationSource, SymbolExprMap, collect_upvalue_candidate_symbols,
    substitute_rule_bindings_for_rhs,
};

pub(in crate::runtime) fn own_value(s: &Session, name: Symbol) -> Result<Option<Expr>, EvalError> {
    if let Some(def) = s.definitions.get(&name) {
        if let Some(value) = def.own_value.as_ref().or(def.delayed_own_value.as_ref()) {
            return Ok(Some(value.clone()));
        }
    }
    Ok(after_stored(s, name))
}

/// A valueless Block entry shadows the outer binding. Removal comes last:
/// the declaration/load and a stored (possibly guarded) value take priority.
pub(in crate::runtime::vm) fn after_stored(s: &Session, name: Symbol) -> Option<Expr> {
    match s.dynamic_own_value_binding(&name) {
        Some(value) => Some(value.unwrap_or(Expr::Atom(Atom::Symbol(name)))),
        None if s.removed_symbols.contains(&name) => {
            Some(crate::runtime::removed_symbol_expr(&name))
        }
        None => None,
    }
}

/// Resolve a bare user symbol whose immediate own value is already a
/// self-evaluating atom. Only unobserved machines take this boundary-free read;
/// guards, delayed values, dynamic bindings, stubs, removals and system
/// symbols keep the ordinary symbol evaluation path.
pub(in crate::runtime::vm) fn direct_own_value_atom(
    s: &Session,
    name: Symbol,
    program: &super::super::bytecode::Program,
) -> Option<Expr> {
    let definition = s.definitions.get(&name)?;
    if definition.delayed_own_value.is_some() || !definition.own_value_guards().is_empty() {
        return None;
    }
    let value = definition.own_value.as_ref()?;
    if !crate::runtime::expr_is_self_evaluating_atom(value)
        || name.is_system()
        || s.dynamic_own_value_binding(&name).is_some()
        || s.vm_loads_stub(&name)
        || s.removed_symbols.contains(&name)
        || !super::unobserved(program, s)
    {
        return None;
    }
    Some(value.clone())
}

pub(in crate::runtime::vm) fn own_guard(
    s: &Session,
    name: Symbol,
    body: &Expr,
    program: &super::super::bytecode::Program,
) -> Option<super::super::scope::Next> {
    let guards = s.definitions.get(&name)?.own_value_guards();
    use super::super::scope::{Next, Phase};
    let first = guards.first()?;
    let literal_true = guards.len() == 1
        && matches!(
            first,
            Expr::Atom(Atom::Symbol(symbol))
                if symbol.is_system_name("True") && symbol.identity().is_none()
        );
    #[cfg(test)]
    let turn_observed = super::super::machine::probe::observing_turns();
    #[cfg(not(test))]
    let turn_observed = false;
    if literal_true && !turn_observed && super::unobserved(program, s) {
        if let Expr::Atom(Atom::Symbol(symbol)) = first {
            if s.symbol_is_atom_evaluation_stable_uncached(symbol) {
                if crate::runtime::expr_is_self_evaluating_atom(body) {
                    return Some(Next::Return(body.clone()));
                }
                let symbol_expr = Expr::Atom(Atom::Symbol(name));
                return Some(if body == &symbol_expr {
                    Next::Return(symbol_expr)
                } else {
                    Next::OwnValue(name, body.clone())
                });
            }
        }
    }
    let phase = if guards.len() == 1
        && matches!(
            body,
            Expr::Atom(Atom::Integer(rum_core::IntValue::Small(_)))
        )
        && !program.scalar_observed(s)
    {
        Phase::ScalarGuard(name, body.clone(), Box::new(first.clone()))
    } else {
        Phase::OwnGuard(name, body.clone(), guards.to_vec().into(), 1)
    };
    Some(Next::Eval(first.clone(), phase))
}

pub(in crate::runtime::vm) fn has_own_guards(s: &Session, name: Symbol) -> bool {
    s.definitions
        .get(&name)
        .is_some_and(|d| !d.own_value_guards().is_empty())
}

pub(in crate::runtime::vm) fn supported_upvalues(s: &Session) -> bool {
    s.definitions.values().all(|d| {
        d.up_values
            .iter()
            .all(|r| supported_upvalue_target(s, &r.lhs))
    })
}

fn supported_upvalue_target(s: &Session, mut lhs: &Expr) -> bool {
    loop {
        lhs = crate::runtime::strip_hold_pattern(lhs);
        let Expr::Call { head, args } = lhs else {
            return false;
        };
        if let Some(h) = expr_as_symbol(head) {
            if h.is_system_name("Condition") && args.len() == 2 {
                lhs = &args[0];
                continue;
            }
            // List has an inline scan. A held Function can be stored and
            // inspected, but its literal constructor is NOT an application.
            return !h.is_system()
                || h.identity().is_none()
                    && (h.is_system_name("List")
                        || h.is_system_name("Function") && parse_function(lhs).is_some())
                || super::super::routes::descriptor(h).is_some_and(|d| d.primitive())
                || s.vm_build_target(*h);
        }
        // Both the compact data application and the general callable route
        // scan direct argument tags before their subvalue/body stage.
        return super::data_owner(head).is_some()
            || matches!(head.as_ref(), Expr::Call {head: ctor, ..} if expr_as_symbol(ctor)
                .is_some_and(|name| name.identity().is_none() && name.is_system_name("Function")))
                && parse_function(head).is_some();
    }
}

impl Session {
    /// A serialized table and a tagged store must pass the same check
    /// before either can publish an upvalue. Invalid tags still receive the
    /// language's tagpos/tagnf diagnostic from the target classifier.
    pub(in crate::runtime) fn vm_check_upvalue(
        &self,
        tag: Option<Symbol>,
        lhs: &Expr,
    ) -> Result<(), EvalError> {
        use crate::runtime::{
            TaggedDefinitionTarget, classify_tagged_definition, collect_upset_target_symbols,
        };
        if !supported_upvalue_target(self, lhs) {
            let writable = match tag {
                Some(owner) => {
                    !self.symbol_is_protected(&owner)
                        && matches!(
                            classify_tagged_definition(&owner, lhs),
                            Ok(TaggedDefinitionTarget::UpValue(_))
                        )
                }
                None => collect_upset_target_symbols(lhs)
                    .iter()
                    .any(|t| !self.symbol_is_protected(t)),
            };
            if writable {
                return Err(error("unsupported upvalue target"));
            }
        }
        Ok(())
    }
}

// A synchronous arithmetic hit must be wholly structural. Every other
// shape (including a guard or option default) goes to the resumable scan.
fn simple_pattern(expr: &Expr) -> bool {
    let mut pending = vec![expr];
    while let Some(node) = pending.pop() {
        let Expr::Call { head, args } = node else {
            continue;
        };
        if is_system_symbol_name(head, "Pattern") {
            let [Expr::Atom(Atom::Symbol(_)), blank] = args.as_ref() else {
                return false;
            };
            if call_items_with_head(blank, &system_expr("Blank")).is_none() {
                return false;
            }
            pending.push(blank);
        } else if is_system_symbol_name(head, "Blank") {
            if !matches!(args.as_ref(), [] | [Expr::Atom(Atom::Symbol(_))]) {
                return false;
            }
        } else if expr_as_symbol(head).is_some_and(|h| !h.is_system() || h.name() == "List") {
            pending.extend(args.iter());
        } else {
            return false;
        }
    }
    true
}

/// Apply only a checked structural matcher. The caller schedules the selected
/// RHS as bytecode, including when it is the generated update of a held target.
fn match_rhs(
    s: &mut Session,
    candidate: &Expr,
    source: RuleApplicationSource,
    owner: Symbol,
    observed: bool,
    lhs: &Expr,
    rhs: &Expr,
    matcher: crate::runtime::MatcherNode,
    revision: u64,
    splice: bool,
) -> Result<Option<Expr>, EvalError> {
    let matcher = if revision == s.attribute_revision {
        matcher
    } else {
        s.compile_down_value_matcher(lhs, &[])
    };
    let matched = s.match_compiled_owned(matcher, candidate.clone(), SymbolExprMap::default())?;
    if !matched.matched {
        return Ok(None);
    }
    let _source =
        observed.then(|| crate::runtime::profiling::expression_rebuild_source_symbol(owner));
    let body = substitute_rule_bindings_for_rhs(rhs, &matched.bindings, splice);
    s.push_rule_applied_trace(source, candidate, lhs, &body);
    Ok(Some(body))
}

pub(in crate::runtime::vm) fn upvalue(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
    turn: Option<Turn<'_>>,
) -> Result<Option<Expr>, EvalError> {
    match structural_upvalue(s, head, args, turn)? {
        Structural::Hit(expr) => Ok(Some(expr)),
        Structural::Miss => Ok(None),
        Structural::Scan(message) => Err(error(message)),
    }
}

pub(super) enum Structural {
    Hit(Expr),
    Miss,
    Scan(&'static str),
}

/// Refuse the synchronous matcher before a guard or a nonstructural node.
/// An ordinary primitive can then hand off to the suspending definition scan.
pub(super) fn structural_upvalue(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
    mut turn: Option<Turn<'_>>,
) -> Result<Structural, EvalError> {
    let result = structural_scan(s, head, args, &mut turn)?;
    if !matches!(result, Structural::Hit(_)) {
        if let Some(mut p) = turn {
            p.miss();
        }
    }
    Ok(result)
}

fn structural_scan(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
    turn: &mut Option<Turn<'_>>,
) -> Result<Structural, EvalError> {
    let source = RuleApplicationSource::UpValue;
    let candidate = Expr::call_with_shared_args(head.clone(), args.clone());
    for symbol in collect_upvalue_candidate_symbols(args) {
        let Some(d) = s.definitions.get(&symbol) else {
            continue;
        };
        if let Some(p) = turn {
            p.enter_scan(
                s,
                crate::runtime::profiling::logical::PhaseKey::CallStageUpValues,
                symbol,
            );
        }
        for (index, rule) in d.up_values.clone().into_iter().enumerate() {
            let identity = Rule { symbol, index };
            if let Some(p) = turn {
                p.candidate(Some(source), identity);
            }
            let Expr::Call {
                head: rule_head,
                args: slots,
            } = &rule.lhs
            else {
                return Ok(Structural::Scan("unsupported upvalue target"));
            };
            if rule_head.as_ref() != head {
                // A Condition on the entire lhs wraps the dispatch head.
                // Do not skip its guest guard as a nonmatching symbol.
                if is_system_symbol_name(rule_head, "Condition")
                    && matches!(slots.as_ref(), [Expr::Call {head: inner,..}, _] if inner.as_ref() == head)
                {
                    return Ok(Structural::Scan("unsupported upvalue pattern"));
                }
                if let Some(p) = turn {
                    p.skipped(Some(source), identity);
                }
                continue;
            }
            if !rule.guards.is_empty() || !slots.iter().all(simple_pattern) {
                return Ok(Structural::Scan("unsupported upvalue pattern"));
            }
            let body = match_rhs(
                s,
                &candidate,
                source,
                symbol,
                turn.is_some(),
                &rule.lhs,
                &rule.rhs,
                rule.matcher,
                rule.matcher_attribute_revision,
                rule.rhs_may_splice_without_bindings,
            )?;
            if let Some(p) = turn {
                p.matched(Some(source), identity, body.is_some());
            }
            if let Some(body) = body {
                if let Some(p) = turn {
                    p.compact_rhs(s, source, symbol, index);
                }
                return Ok(Structural::Hit(body));
            }
        }
    }
    Ok(Structural::Miss)
}

fn options_definition(lhs: &Expr) -> bool {
    let Expr::Call { head, args } = lhs else {
        return false;
    };
    let [
        Expr::Call {
            head: pattern_head,
            args: pattern_args,
        },
    ] = args.as_ref()
    else {
        return false;
    };
    pattern_args.is_empty()
        && expr_as_symbol(pattern_head).is_some_and(|symbol| {
            symbol.is_system_name("OptionsPattern") && symbol.identity().is_none()
        })
        && expr_as_symbol(head).is_some_and(|symbol| !symbol.is_system())
}

impl Machine {
    pub(in crate::runtime::vm) fn scoped_options_call(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: &SharedArgs,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<bool, EvalError> {
        let Some(def) = s.definitions.get(&name) else {
            return Ok(false);
        };
        // A guard or an argument tag can still decline an otherwise valid
        // options call. Check those exclusions before inspecting the pattern.
        let Some(rule) = def.down_values.first().filter(|rule| {
            rule.guards.is_empty() && !s.has_up_value_definitions && options_definition(&rule.lhs)
        }) else {
            return Ok(false);
        };
        let call = Expr::call_with_shared_args(Expr::Atom(Atom::Symbol(name)), args.clone());
        let mut turn = self.child_profile(profile);
        if let Some(p) = &mut turn {
            p.compact_down(s, name);
        }
        let Some(scope) = s.option_value_scope_for_definition(&rule.lhs, &call) else {
            if let Some(p) = turn {
                p.fast_outcome(name, false);
            }
            return Ok(false);
        };
        if let Some(mut p) = turn {
            p.fast_outcome(name, true);
            p.compact_rhs(s, RuleApplicationSource::DownValue, name, 0);
        }
        let body = rule.rhs.clone();
        s.push_rule_applied_trace(
            RuleApplicationSource::DownValue,
            &call,
            &rule.lhs.clone(),
            &body,
        );
        self.enter_options_body(s, scope, body)
    }

    // Keep scope construction off the ordinary definition lookup stack.
    #[inline(never)]
    fn enter_options_body(
        &mut self,
        s: &mut Session,
        scope: crate::runtime::options::OptionValueScope,
        body: Expr,
    ) -> Result<bool, EvalError> {
        s.option_value_scopes.push(scope);
        s.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::OptionValueScopes,
        );
        self.scope_step(
            s,
            super::super::scope::Next::Eval(body, super::super::scope::Phase::PopOptions),
        )?;
        Ok(true)
    }
}
