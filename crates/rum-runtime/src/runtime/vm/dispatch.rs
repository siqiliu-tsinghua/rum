//! Resolve calls against this session's installed catalog and downvalues.
use super::bytecode::{Parameter, unary_pattern};
use super::error;
use super::frames::{Code, Frame};
use super::machine::Machine;
use crate::runtime::{
    BuiltinFn, EvalError, RuleApplicationSource, Session, SymbolExprMap,
    substitute_rule_bindings_for_rhs,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};

pub(super) fn require_stable_symbol(session: &mut Session, name: &Symbol) -> Result<(), EvalError> {
    if session.symbol_is_atom_evaluation_stable(name) {
        return Ok(());
    }
    // An arithmetic tag alone cannot rewrite a bare user symbol.
    if !session.vm_inert_arithmetic_tag(name) {
        return Err(error(&format!("unsupported symbol evaluation for {name}")));
    }
    Ok(())
}

impl Session {
    pub(in crate::runtime) fn vm_inert_arithmetic_tag(&self, name: &Symbol) -> bool {
        self.engine.enabled()
            && !name.is_system()
            && !self.removed_symbols.contains(name)
            && !self.declared_stubs.contains(name)
            && self.dynamic_own_value_binding(name).is_none()
            && self.definitions.get(name).is_some_and(|d| {
                !d.up_values.is_empty() && d.own_value.is_none() && d.delayed_own_value.is_none()
            })
    }
}

impl Machine {
    pub(super) fn call_unary(
        &mut self,
        session: &mut Session,
        name: Symbol,
        arg: Expr,
    ) -> Result<(), EvalError> {
        if !session.symbol_is_atom_evaluation_stable(&name) {
            if session.vm_loads_stub(&name) {
                return self.apply_package_stub(session, name, vec![arg]);
            }
            if let Some(head) = super::guest::own_value(session, name)? {
                return self.apply_named_value(session, name, head, vec![arg]);
            }
            if !session.vm_inert_arithmetic_tag(&name) {
                return Err(error(&format!("unsupported symbol evaluation for {name}")));
            }
        }
        self.call_resolved_unary(session, name, arg)
    }

    pub(super) fn call_resolved_unary(
        &mut self,
        session: &mut Session,
        name: Symbol,
        arg: Expr,
    ) -> Result<(), EvalError> {
        if !session.attribute_set_for_symbol(&name).is_empty() {
            return Err(error("unsupported attributes on user call"));
        }
        if matches!(&arg,Expr::Call { head,.. } if crate::runtime::is_system_symbol_name(head,"Sequence"))
        {
            return self.general_call(session, name, super::guest::user_arguments(vec![arg]));
        }
        if session.has_up_value_definitions {
            return self.general_call(session, name, vec![arg].into());
        }
        if let Some(def) = session.definitions.get(&name) {
            for (index, rule) in def.down_values.iter().enumerate() {
                let Ok((literal, param)) = unary_pattern(&rule.lhs) else {
                    return self.general_call(session, name, vec![arg].into());
                };
                if !rule.delayed || !rule.guards.is_empty() {
                    return self.general_call(session, name, vec![arg].into());
                }
                if param.is_none() && literal != &arg {
                    continue;
                }
                let id = self
                    .program
                    .definition(session, &rule.lhs, &rule.rhs, param)?;
                let block = self.program.definitions[id].body;
                self.program.selected_rule(name, index);
                let source = if self.program.tracing {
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
                    session.push_rule_applied_trace(
                        RuleApplicationSource::DownValue,
                        &input,
                        &lhs,
                        &rhs,
                    );
                    Some(rhs)
                } else {
                    None
                };
                let locals = if param.is_some() {
                    vec![arg]
                } else {
                    Vec::new()
                };
                self.frames.push(Frame::Code(Code::new(
                    block,
                    self.values.len(),
                    locals,
                    source,
                )));
                return Ok(());
            }
        }
        self.values
            .push(Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg]));
        Ok(())
    }

    pub(super) fn general_call(
        &mut self,
        session: &mut Session,
        name: Symbol,
        args: SharedArgs,
    ) -> Result<(), EvalError> {
        if self.scoped_options_call(session, name, &args)? {
            return Ok(());
        }
        if let Some(body) = super::guest::user_rule(session, name, &args)? {
            return self.push_expression(session, body, false);
        }
        self.values.push(Expr::call_with_shared_args(
            Expr::Atom(Atom::Symbol(name)),
            args,
        ));
        Ok(())
    }
}

/// Sandbox denial produces a guest value. Unsupported dispatch is a VM error.
pub(in crate::runtime) fn admitted(
    session: &mut Session,
    name: &str,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    admitted_symbol(session, Symbol::system(name))
}

pub(super) fn admitted_symbol(
    session: &mut Session,
    symbol: Symbol,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    let name = symbol.name();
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
    let mut attributes = if spec.attributes.is_empty() {
        crate::runtime::default_system_attribute_set(&symbol)
    } else {
        spec.attributes
    };
    let mut actual = session.attribute_set_for_symbol(&symbol);
    if actual != attributes && super::scope::admits(&symbol) {
        actual.remove(crate::runtime::Attribute::Protected);
        attributes.remove(crate::runtime::Attribute::Protected);
    }
    if !(session.engine.supports(&symbol) || session.vm_witness_admitted(symbol))
        || actual != attributes
    {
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
    symbol: Symbol,
    args: SharedArgs,
) -> Result<Expr, EvalError> {
    match admitted_symbol(session, symbol)? {
        Ok(handler) => {
            session.run_builtin_handler(handler, &Expr::Atom(Atom::Symbol(symbol)), &args)
        }
        Err(denied) => Ok(denied),
    }
}
