//! Branch destinations and the held syntax needed for a symbolic result.
use super::bytecode::Parameter;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    SymbolExprMap, is_system_symbol_name, substitute_lexical_bindings, substitute_slots,
    system_expr, truthiness_symbol,
};
use rum_core::{Expr, Symbol};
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
            1 if self.negate => {
                let value = residual.remove(0);
                if let Expr::Call { head, args } = &value {
                    if is_system_symbol_name(head, "Not") && args.len() == 1 {
                        return args[0].clone();
                    }
                }
                Expr::call(system_expr("Not"), vec![value])
            }
            1 => residual.remove(0),
            _ => Expr::call(system_expr(self.head.name()), residual),
        }
    }
}

fn boolean(truth: bool) -> Expr {
    system_expr(if truth { "True" } else { "False" })
}
