//! Resolve calls against this session's installed catalog and downvalues.
use super::bytecode::{Parameter, Program, unary_pattern};
use super::error;
use super::frames::Code;
use crate::runtime::{
    BuiltinFn, EvalError, RuleApplicationSource, Session, SymbolExprMap,
    substitute_rule_bindings_for_rhs, system_expr,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};

pub(super) fn require_stable_symbol(session: &mut Session, name: &Symbol) -> Result<(), EvalError> {
    if name.is_system_name("Nothing") || !session.symbol_is_atom_evaluation_stable(name) {
        return Err(error(&format!("unsupported symbol evaluation for {name}")));
    }
    Ok(())
}

pub(super) fn callee(
    session: &mut Session,
    program: &mut Program,
    name: Symbol,
    arg: &Expr,
    base: usize,
) -> Result<Option<Code>, EvalError> {
    require_stable_symbol(session, &name)?;
    if !session.attribute_set_for_symbol(&name).is_empty() {
        return Err(error("unsupported attributes on user call"));
    }
    let Some(def) = session.definitions.get(&name) else {
        return Ok(None);
    };
    for rule in &def.down_values {
        if !rule.delayed || !rule.guards.is_empty() {
            return Err(error("unsupported session downvalue"));
        }
        let (literal, param) = unary_pattern(&rule.lhs)?;
        if param.is_none() && literal != arg {
            continue;
        }
        let id = program.definition(session, &rule.lhs, &rule.rhs)?;
        let block = program.definitions[id].body;
        let source = if program.tracing {
            let mut bindings = SymbolExprMap::default();
            if let Some(Parameter::Named(symbol)) = param {
                bindings.insert(symbol, arg.clone());
            }
            let rhs = substitute_rule_bindings_for_rhs(
                &rule.rhs,
                &bindings,
                rule.rhs_may_splice_without_bindings,
            );
            let lhs = rule.lhs.clone();
            let input = Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg.clone()]);
            session.push_rule_applied_trace(RuleApplicationSource::DownValue, &input, &lhs, &rhs);
            Some(rhs)
        } else {
            None
        };
        let locals = if param.is_some() {
            vec![arg.clone()]
        } else {
            Vec::new()
        };
        return Ok(Some(Code::new(block, base, locals, source)));
    }
    Ok(None)
}

/// Sandbox denial produces a guest value. Unsupported dispatch is a VM error.
pub(super) fn admitted(
    session: &mut Session,
    name: &str,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    let symbol = Symbol::system(name);
    if session
        .definitions
        .get(&symbol)
        .is_some_and(|d| !d.is_empty())
    {
        return Err(error(&format!("unsupported definitions on {name}")));
    }
    let spec = session
        .builtin_dispatch_spec_for_symbol(&symbol)
        .ok_or_else(|| error(&format!("builtin {name} is not installed")))?;
    let handler = spec
        .handler
        .ok_or_else(|| error(&format!("builtin {name} has no handler")))?;
    let attributes = if spec.attributes.is_empty() {
        crate::runtime::default_system_attribute_set(&symbol)
    } else {
        spec.attributes
    };
    if !session.engine.supports(name) || session.attribute_set_for_symbol(&symbol) != attributes {
        return Err(error(&format!(
            "unsupported handler or attributes for {name}"
        )));
    }
    Ok(session
        .ensure_capability_allowed(name, spec.capability)
        .map(|()| handler))
}

pub(super) fn dispatch(
    session: &mut Session,
    name: &str,
    args: SharedArgs,
) -> Result<Expr, EvalError> {
    match admitted(session, name)? {
        Ok(handler) => session.run_builtin_handler(handler, &system_expr(name), &args),
        Err(denied) => Ok(denied),
    }
}
