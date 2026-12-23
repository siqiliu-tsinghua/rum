//! Branch destinations and the held syntax needed for a symbolic result.
use super::bytecode::Parameter;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    SymbolExprMap, expr_as_symbol, is_system_symbol_name, substitute_lexical_bindings,
    substitute_slots, system_expr, truthiness_symbol,
};
use rum_core::{Atom, Expr, Symbol};
use std::collections::BTreeSet;

#[derive(Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Branch {
    pub when_false: usize,
    pub when_unknown: usize,
}

#[derive(Clone, Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Held {
    pub expr: Expr,
    pub(super) parameters: Vec<Parameter>,
}

impl Held {
    pub(super) fn new(expr: &Expr, parameters: &[Parameter]) -> Self {
        Self {
            expr: expr.clone(),
            parameters: parameters.to_vec(),
        }
    }

    pub fn instantiate(&self, locals: &[Expr]) -> Expr {
        #[cfg(test)]
        tests::INSTANTIATIONS.set(tests::INSTANTIATIONS.get() + 1);
        Self::instantiate_source(&self.expr, &self.parameters, locals)
    }

    pub(super) fn instantiate_source(
        source: &Expr,
        parameters: &[Parameter],
        locals: &[Expr],
    ) -> Expr {
        if locals.is_empty() {
            return source.clone();
        }
        if parameters.len() == locals.len()
            && parameters
                .iter()
                .all(|parameter| matches!(parameter, Parameter::Named(_)))
            && locals.iter().all(|local| matches!(local, Expr::Atom(_)))
        {
            if let Some(replacement) = instantiate_symbol_atoms_changed(source, parameters, locals)
            {
                return replacement.unwrap_or_else(|| source.clone());
            }
        }
        let mut names = SymbolExprMap::default();
        for (parameter, value) in parameters.iter().zip(locals) {
            if let Parameter::Named(symbol) = parameter {
                names.insert(*symbol, value.clone());
            }
        }
        let expr = substitute_lexical_bindings(source, &names, &BTreeSet::new());
        if let Some(Parameter::Slot(arity)) = parameters.last() {
            substitute_slots(&expr, &locals[locals.len() - arity..])
        } else {
            expr
        }
    }
}

/// Completion takes either a real source (also available for tracing) or
/// the proof from an untraced comparison against the borrowed instruction.
pub(super) enum CallSource<'a> {
    Actual(&'a Expr),
    Compared(CallComparison),
}

impl<'a> From<&'a Expr> for CallSource<'a> {
    fn from(source: &'a Expr) -> Self {
        Self::Actual(source)
    }
}

impl From<CallComparison> for CallSource<'_> {
    fn from(proof: CallComparison) -> Self {
        Self::Compared(proof)
    }
}

/// The only facts about an unobserved source that completion consumes.
pub(super) enum CallComparison {
    Equal,
    Changed { stored_value: bool },
}

impl CallComparison {
    pub(super) fn compare(source: &Expr, result: &Expr) -> Self {
        if source == result {
            Self::Equal
        } else {
            Self::changed(source)
        }
    }

    fn changed(source: &Expr) -> Self {
        Self::Changed {
            stored_value: matches!(source, Expr::Call { head, .. } if is_system_symbol_name(head, "Set")),
        }
    }
}

impl Held {
    /// Compare a unary call or pair of calls with the same substitution as
    /// `instantiate_symbol_atoms_changed`. Even after an answer mismatch we
    /// must prove every source head and reach the actual Named parameter.
    pub(super) fn compare_symbol_chain(
        &self,
        fresh: &Symbol,
        result: &Expr,
    ) -> Option<CallComparison> {
        fn unary(expr: &Expr) -> Option<(&Symbol, &Expr)> {
            let Expr::Call { head, args } = expr else {
                return None;
            };
            let [arg] = args.as_ref() else { return None };
            Some((expr_as_symbol(head)?, arg))
        }

        let [Parameter::Named(bound)] = self.parameters.as_slice() else {
            return None;
        };
        if bound.is_system() || fresh.is_system() || bound == fresh {
            return None;
        }
        let mut source = &self.expr;
        let mut answer = Some(result);
        for _ in 0..2 {
            let (head, arg) = unary(source)?;
            if !atom_substitution_head(head) {
                return None;
            }
            answer = match answer.and_then(unary) {
                Some((actual, child)) if actual == head => Some(child),
                _ => None,
            };
            if expr_as_symbol(arg) == Some(bound) {
                return Some(if answer.and_then(expr_as_symbol) == Some(fresh) {
                    CallComparison::Equal
                } else {
                    CallComparison::changed(&self.expr)
                });
            }
            source = arg;
        }
        None
    }
}

fn atom_substitution_head(name: &Symbol) -> bool {
    name.is_system()
        && name.identity().is_none()
        && matches!(
            name.name(),
            "Hold"
                | "HoldComplete"
                | "HoldPattern"
                | "HoldAll"
                | "HoldAllComplete"
                | "List"
                | "Sow"
                | "Reap"
                | "Set"
                | "Do"
                | "CompoundExpression"
        )
}

/// Substitution of an atom-valued Named parameter over heads whose lexical
/// substitution is purely structural. Binding or wrapper-sensitive heads
/// return None so the general lexical walk handles shadowing and escaping.
/// `Some(None)` means unchanged; `Some(Some(expr))` is the substituted call.
fn instantiate_symbol_atoms_changed(
    expr: &Expr,
    parameters: &[Parameter],
    locals: &[Expr],
) -> Option<Option<Expr>> {
    match expr {
        Expr::Atom(Atom::Symbol(symbol)) => {
            for (parameter, value) in parameters.iter().zip(locals) {
                if let Parameter::Named(bound) = parameter {
                    if bound == symbol {
                        return Some(Some(value.clone()));
                    }
                }
            }
            Some(None)
        }
        Expr::Atom(_) => Some(None),
        Expr::Call { head, args } => {
            let Expr::Atom(Atom::Symbol(name)) = head.as_ref() else {
                return None;
            };
            if !atom_substitution_head(name) {
                return None;
            }
            let mut changed: Option<Vec<Expr>> = None;
            for (index, arg) in args.iter().enumerate() {
                match instantiate_symbol_atoms_changed(arg, parameters, locals)? {
                    None => {
                        if let Some(values) = &mut changed {
                            values.push(arg.clone());
                        }
                    }
                    Some(value) => {
                        changed
                            .get_or_insert_with(|| args[..index].to_vec())
                            .push(value);
                    }
                }
            }
            Some(changed.map(|values| {
                #[cfg(test)]
                tests::REBUILDS.set(tests::REBUILDS.get() + 1);
                Expr::call(head.as_ref().clone(), values)
            }))
        }
    }
}

#[derive(Clone, Copy, Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Logic {
    head: Symbol,
    stop: bool,
    negate: bool,
}

impl Logic {
    pub fn new(head: Symbol) -> Self {
        Self {
            head,
            stop: head.is_system_name("Or") || head.is_system_name("Nor"),
            negate: head.is_system_name("Nand") || head.is_system_name("Nor"),
        }
    }

    pub(super) fn residual_shape(self) -> (Symbol, bool) {
        (self.head, self.negate)
    }

    pub fn short_circuit(self, operand: &Expr) -> Option<Expr> {
        (truthiness_symbol(operand) == Some(self.stop)).then(|| boolean(self.stop ^ self.negate))
    }

    pub fn finish(self, values: Vec<Expr>) -> Expr {
        let mut residual = Vec::new();
        for value in values {
            if truthiness_symbol(&value).is_some() {
                continue;
            }
            match value {
                Expr::Call { head, args }
                    if !self.negate && is_system_symbol_name(&head, self.head.name()) =>
                {
                    residual.extend(args)
                }
                value => residual.push(value),
            }
        }
        match residual.len() {
            0 => boolean(!self.stop ^ self.negate),
            // The completion revisits this syntax. Relation negation (like
            // double negation) belongs to the installed Not handler.
            1 if self.negate => Expr::call(system_expr("Not"), residual),
            1 => residual.remove(0),
            _ => Expr::call(system_expr(self.head.name()), residual),
        }
    }
}

fn boolean(truth: bool) -> Expr {
    system_expr(if truth { "True" } else { "False" })
}

#[cfg(test)]
pub(super) mod tests;
