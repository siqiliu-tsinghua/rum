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
    Ok(s.dynamic_own_value_binding(&name).flatten())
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
    let phase = if guards.len() == 1
        && matches!(
            body,
            Expr::Atom(Atom::Integer(rum_core::IntValue::Small(_)))
        )
        && !program.scalar_observed(s)
    {
        Phase::ScalarGuard(name, body.clone(), first.clone())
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

fn unguarded_target(lhs: &Expr) -> &Expr {
    match call_items_with_head(lhs, &system_expr("Condition")) {
        Some([inner, _]) => inner,
        _ => lhs,
    }
}

pub(in crate::runtime::vm) fn supported_upvalue_target(s: &Session, lhs: &Expr) -> bool {
    let Expr::Call { head, .. } = unguarded_target(lhs) else {
        return false;
    };
    if let Some(h) = expr_as_symbol(head) {
        return !h.is_system()
            || super::super::routes::descriptor(h).is_some_and(|d| d.primitive())
            || s.vm_build_target(*h);
    }
    // An applied Function has its own pre-body definition scan. This is not
    // a grant to intercept the Function constructor or an instruction ABI.
    matches!(head.as_ref(), Expr::Call {head: ctor, ..} if expr_as_symbol(ctor)
        .is_some_and(|name| name.identity().is_none() && name.is_system_name("Function")))
        && parse_function(head).is_some()
}

// Only these matcher nodes are wholly structural. Guards, option defaults,
// sequence patterns and pattern tests must wait for their own guest frames.
fn simple_pattern(expr: &Expr, typed: bool, definitions: bool) -> bool {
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
            if !(args.is_empty() || typed && matches!(args.as_ref(), [Expr::Atom(Atom::Symbol(_))]))
            {
                return false;
            }
        } else if definitions && is_system_symbol_name(head, "OptionsPattern") && args.is_empty() {
            continue;
        } else if definitions
            && is_system_symbol_name(head, "Optional")
            && (1..=2).contains(&args.len())
        {
            pending.push(&args[0]);
        } else if definitions && is_system_symbol_name(head, "Condition") && args.len() == 2 {
            pending.push(&args[0]);
        } else if definitions && matches!(head.as_ref(), Expr::Call { .. }) {
            pending.push(head);
            pending.extend(args.iter());
        } else if expr_as_symbol(head).is_some_and(|h| {
            !h.is_system() || h.name() == "List" || definitions && h.name() == "Default"
        }) {
            pending.extend(args.iter());
        } else {
            return false;
        }
    }
    true
}

pub(in crate::runtime::vm) fn supported_definition(s: &Session, lhs: &Expr) -> bool {
    // A Build can scan the same structural operand patterns as a user
    // call. Do not widen the pattern subset for ordinary native handlers.
    if let Expr::Call { head, args } = unguarded_target(lhs) {
        if expr_as_symbol(head).is_some_and(|h| s.vm_build_target(*h)) {
            return args.iter().all(|arg| simple_pattern(arg, true, true));
        }
    }
    options_definition(lhs)
        || simple_pattern(lhs, true, true)
        || call_items_with_head(lhs, &system_expr("MessageName")).is_some()
}

/// Apply only a checked structural matcher. The caller schedules the selected
/// RHS as bytecode, including when it is the generated update of a held target.
fn match_rhs(
    s: &mut Session,
    candidate: &Expr,
    source: RuleApplicationSource,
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
    let body = substitute_rule_bindings_for_rhs(rhs, &matched.bindings, splice);
    s.push_rule_applied_trace(source, candidate, lhs, &body);
    Ok(Some(body))
}

pub(in crate::runtime::vm) fn upvalue(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Option<Expr>, EvalError> {
    match structural_upvalue(s, head, args)? {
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
) -> Result<Structural, EvalError> {
    let candidate = Expr::call_with_shared_args(head.clone(), args.clone());
    for symbol in collect_upvalue_candidate_symbols(args) {
        let Some(d) = s.definitions.get(&symbol) else {
            continue;
        };
        for rule in d.up_values.clone() {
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
                continue;
            }
            if !rule.guards.is_empty() || !slots.iter().all(|arg| simple_pattern(arg, true, false))
            {
                return Ok(Structural::Scan("unsupported upvalue pattern"));
            }
            if let Some(body) = match_rhs(
                s,
                &candidate,
                RuleApplicationSource::UpValue,
                &rule.lhs,
                &rule.rhs,
                rule.matcher,
                rule.matcher_attribute_revision,
                rule.rhs_may_splice_without_bindings,
            )? {
                return Ok(Structural::Hit(body));
            }
        }
    }
    Ok(Structural::Miss)
}

pub(in crate::runtime::vm) fn user_rule(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
) -> Result<Option<Expr>, EvalError> {
    super::super::dispatch::require_stable_symbol(s, &name)?;
    if !s.attribute_set_for_symbol(&name).is_empty() {
        return Err(error("unsupported attributes on user call"));
    }
    let head = Expr::Atom(Atom::Symbol(name));
    if s.has_up_value_definitions {
        if let Some(body) = upvalue(s, &head, args)? {
            return Ok(Some(body));
        }
    }
    let Some(def) = s.definitions.get(&name) else {
        return Ok(None);
    };
    if !def.sub_values.is_empty() {
        return Err(error("unsupported session subvalues"));
    }
    let candidate = Expr::call_with_shared_args(head, args.clone());
    for rule in def.down_values.clone() {
        if !rule.guards.is_empty() || !simple_pattern(&rule.lhs, false, false) {
            return Err(error("unsupported session downvalue"));
        }
        if let Some(body) = match_rhs(
            s,
            &candidate,
            RuleApplicationSource::DownValue,
            &rule.lhs,
            &rule.rhs,
            rule.matcher,
            rule.matcher_attribute_revision,
            rule.rhs_may_splice_without_bindings,
        )? {
            return Ok(Some(body));
        }
    }
    Ok(None)
}

fn options_definition(lhs: &Expr) -> bool {
    matches!(lhs,Expr::Call{head,args} if expr_as_symbol(head).is_some_and(|s|!s.is_system())
        && matches!(args.as_ref(),[p] if matches!(call_items_with_head(p,&system_expr("OptionsPattern")),Some([]))))
}

impl Machine {
    pub(in crate::runtime::vm) fn scoped_options_call(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<bool, EvalError> {
        let Some(def) = s.definitions.get(&name) else {
            return Ok(false);
        };
        let Some(rule) = def
            .down_values
            .first()
            .filter(|rule| options_definition(&rule.lhs))
        else {
            return Ok(false);
        };
        if !rule.guards.is_empty() {
            return Err(error("unsupported guarded OptionsPattern definition"));
        }
        let call = Expr::call_with_shared_args(Expr::Atom(Atom::Symbol(name)), args.clone());
        let Some(scope) = s.option_value_scope_for_definition(&rule.lhs, &call) else {
            return Ok(false);
        };
        let body = rule.rhs.clone();
        s.push_rule_applied_trace(
            RuleApplicationSource::DownValue,
            &call,
            &rule.lhs.clone(),
            &body,
        );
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
