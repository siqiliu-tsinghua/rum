use super::*;
use crate::runtime::{
    RuleApplicationSource, SymbolExprMap, collect_upvalue_candidate_symbols,
    substitute_rule_bindings_for_rhs,
};

pub(in crate::runtime::vm) fn own_value(
    s: &Session,
    name: Symbol,
) -> Result<Option<Expr>, EvalError> {
    if let Some(def) = s.definitions.get(&name) {
        if !def.own_value_guards().is_empty() || def.delayed_own_value.is_some() {
            return Err(error("unsupported guarded or delayed ownvalue"));
        }
        if let Some(value) = &def.own_value {
            return Ok(Some(value.clone()));
        }
    }
    Ok(s.dynamic_own_value_binding(&name).flatten())
}

pub(in crate::runtime::vm) fn supported_upvalues(s: &Session) -> bool {
    s.definitions.values().all(|definition| {
        definition
            .up_values
            .iter()
            .all(|rule| matches!(&rule.lhs, Expr::Call { head, .. } if arithmetic_head(head)))
    })
}

fn arithmetic_head(expr: &Expr) -> bool {
    is_system_symbol_name(expr, "Plus") || is_system_symbol_name(expr, "Times")
}

// Only unguarded arithmetic patterns with literal heads and single blanks are
// synchronous. Guards, option defaults and pattern tests can reenter the guest.
fn structural(s: &mut Session, expr: &Expr, preparing: bool) -> bool {
    match expr {
        Expr::Atom(Atom::Symbol(name)) => {
            super::super::dispatch::require_stable_symbol(s, name).is_ok()
        }
        Expr::Atom(Atom::Integer(_) | Atom::String(_)) => true,
        Expr::Atom(_) => false,
        Expr::Call { head, args } if is_system_symbol_name(head, "Pattern") => {
            let [binding, blank] = args.as_ref() else {
                return false;
            };
            expr_as_symbol(binding).is_some()
                && matches!(
                    call_items_with_head(blank, &system_expr("Blank")),
                    Some([]) | Some([Expr::Atom(Atom::Symbol(_))])
                )
        }
        Expr::Call { head, args } => {
            let Some(symbol) = expr_as_symbol(head) else {
                return false;
            };
            // A pattern-free nested call would be evaluated by the native
            // preparer. Only inspect its data when applying an existing rule.
            let pattern_call = args
                .iter()
                .any(|arg| call_items_with_head(arg, &system_expr("Pattern")).is_some());
            let inert = !symbol.is_system()
                && (!preparing || pattern_call)
                && super::super::dispatch::require_stable_symbol(s, symbol).is_ok()
                && s.definitions
                    .get(symbol)
                    .is_none_or(|d| d.down_values.is_empty() && d.sub_values.is_empty());
            inert && args.iter().all(|arg| structural(s, arg, preparing))
        }
    }
}

fn arithmetic_pattern(s: &mut Session, lhs: &Expr, preparing: bool) -> bool {
    let Expr::Call { head, args } = lhs else {
        return false;
    };
    arithmetic_head(head) && args.iter().all(|arg| structural(s, arg, preparing))
}

pub(super) fn tag(s: &mut Session, args: SharedArgs) -> Result<Expr, EvalError> {
    let [tag, lhs, _] = args.as_ref() else {
        return Err(error("malformed tagged definition"));
    };
    if !expr_as_symbol(tag).is_some_and(|symbol| {
        !symbol.is_system() && super::super::dispatch::require_stable_symbol(s, symbol).is_ok()
    }) || !arithmetic_pattern(s, lhs, true)
    {
        return Err(error("unsupported tagged definition pattern"));
    }
    dispatch(s, "TagSetDelayed", args)
}

pub(in crate::runtime::vm) fn arithmetic_rule(
    s: &mut Session,
    name: &str,
    operands: &[Expr],
) -> Result<Option<Expr>, EvalError> {
    let head = system_expr(name);
    let args = s.normalize_call_args_shared(
        &head,
        operands.to_vec().into(),
        s.attribute_set_for_symbol(&Symbol::system(name)),
    );
    let candidate = Expr::call_with_shared_args(head.clone(), args.clone());
    for symbol in collect_upvalue_candidate_symbols(&args) {
        let Some(def) = s.definitions.get(&symbol) else {
            continue;
        };
        for rule in def.up_values.clone() {
            let Expr::Call {
                head: rule_head, ..
            } = &rule.lhs
            else {
                return Err(error("unsupported upvalue target"));
            };
            if rule_head.as_ref() != &head {
                continue;
            }
            if !rule.guards.is_empty() || !arithmetic_pattern(s, &rule.lhs, false) {
                return Err(error("unsupported arithmetic upvalue"));
            }
            let matcher = if rule.matcher_attribute_revision == s.attribute_revision {
                rule.matcher
            } else {
                s.compile_down_value_matcher(&rule.lhs, &[])
            };
            let matched =
                s.match_compiled_owned(matcher, candidate.clone(), SymbolExprMap::default())?;
            if matched.matched {
                let rhs = substitute_rule_bindings_for_rhs(
                    &rule.rhs,
                    &matched.bindings,
                    rule.rhs_may_splice_without_bindings,
                );
                s.push_rule_applied_trace(
                    RuleApplicationSource::UpValue,
                    &candidate,
                    &rule.lhs,
                    &rhs,
                );
                return Ok(Some(rhs));
            }
        }
    }
    Ok(None)
}

pub(super) fn store(
    s: &mut Session,
    name: Symbol,
    lhs: Expr,
    rhs: Option<Expr>,
) -> Result<Expr, EvalError> {
    if let Err(denied) = admitted(s, name.name())? {
        return Ok(denied);
    }
    if name.is_system_name("Set") {
        let value = rhs.ok_or_else(|| error("missing Set value"))?;
        let simple = expr_as_symbol(&lhs).is_some_and(|sym| !sym.is_system());
        let message = matches!(
            call_items_with_head(&lhs, &system_expr("MessageName")),
            Some([Expr::Atom(Atom::Symbol(_)), Expr::Atom(Atom::String(_))])
        );
        if !simple && !message {
            return Err(error("unsupported Set target"));
        }
        return s.resume_set_with_rhs(lhs, value);
    }
    let var = expr_as_symbol(&lhs)
        .filter(|sym| !sym.is_system())
        .ok_or_else(|| error("unsupported update target"))?;
    let old = own_value(s, *var)?.ok_or_else(|| error("unbound update target"))?;
    let updated = match (name.name(), &old, rhs) {
        ("AppendTo", Expr::Call { head, args }, Some(item))
            if is_system_symbol_name(head, "List") =>
        {
            let mut elements = args.to_vec();
            elements.push(item);
            Expr::call(system_expr("List"), elements)
        }
        ("Increment", Expr::Atom(Atom::Integer(i)), _) => Expr::integer(i.to_bigint() + 1),
        ("AddTo", Expr::Atom(Atom::Integer(i)), Some(Expr::Atom(Atom::Integer(j)))) => {
            Expr::integer(i.to_bigint() + j.to_bigint())
        }
        _ => return Err(error("unsupported update operands")),
    };
    if !s.ensure_symbol_not_protected_for_write(name.name(), var) {
        return Ok(old);
    }
    s.store_immediate_symbol_own_value(*var, updated.clone());
    Ok(if name.is_system_name("Increment") {
        old
    } else {
        updated
    })
}
