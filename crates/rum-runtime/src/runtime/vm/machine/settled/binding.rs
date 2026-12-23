//! Project an already evaluated binding through syntax that consumes it.
//! A literal Part in the RHS has no binding origin, even if it would
//! construct exactly the same expression as a copied operand.
use super::*;
use crate::runtime::vm::bytecode::Parameter;
use crate::runtime::vm::control::Held;
use crate::runtime::{
    SymbolExprMap, expr_as_non_negative_usize, expr_as_symbol, is_system_symbol_name,
    sequence_items,
};
use rum_core::Symbol;

#[derive(Clone, Copy)]
pub(super) enum Binder<'a> {
    Name(Symbol),
    Rule(Symbol, &'a SymbolExprMap, Option<usize>),
    Slot(usize),
}

impl Binder<'_> {
    // Only a sequence directly inserted in an argument by rule binding
    // substitution is structurally spliced at substitution time.
    fn width(self, arg: &Expr) -> usize {
        let Self::Rule(_, bindings, _) = self else {
            return 1;
        };
        expr_as_symbol(arg)
            .and_then(|n| bindings.get(n))
            .and_then(sequence_items)
            .map_or(1, <[Expr]>::len)
    }

    fn reads(self, expr: &Expr) -> bool {
        match self {
            Self::Name(name) | Self::Rule(name, ..) => expr_as_symbol(expr) == Some(&name),
            Self::Slot(slot) => matches!(expr, Expr::Call {head,args}
                if is_system_symbol_name(head,"Slot") && matches!(args.as_ref(),
                [index] if expr_as_non_negative_usize(index) == Some(slot))),
        }
    }
}

/// Walk the template, not the substituted value. At a parameter occurrence
/// append its new position to the path *within* the original binding.
pub(super) fn project(
    records: &mut Vec<Mark>,
    index: usize,
    keep: usize,
    binder: Binder,
    body: &Expr,
    slot: usize,
) {
    let mut path = Vec::new();
    let mut pending = Vec::new();
    let mut expr = body;
    loop {
        if binder.reads(expr) {
            let mut mark = records[index].clone();
            mark.place = Place::Operand(slot);
            mark.path.truncate(keep);
            if let Binder::Rule(_, _, Some(element)) = binder {
                if let Some(last) = path.last().filter(|i| **i != HEAD) {
                    mark.path.push(*last + element);
                    mark.path.extend(path.iter().rev().skip(1).copied());
                } else {
                    mark.path.push(element);
                    mark.path.extend(path.iter().rev().copied());
                }
            } else {
                mark.path.extend(path.iter().rev().copied());
            }
            records.push(mark);
        } else if let Expr::Call { head, args } = expr {
            pending.push((args.as_ref(), 0));
            path.push(HEAD);
            expr = head;
            continue;
        }
        loop {
            let Some((rest, i)) = pending.pop() else {
                return;
            };
            path.pop();
            if let Some((child, rest)) = rest.split_first() {
                pending.push((rest, i + binder.width(child)));
                path.push(i);
                expr = child;
                break;
            }
        }
    }
}

pub(in crate::runtime::vm) fn held(
    state: &mut Option<Box<State>>,
    depth: usize,
    pc: usize,
    held: &Held,
    out: usize,
) {
    let Some(records) = marks(state) else { return };
    for index in 0..records.len() {
        match records[index].place {
            Place::Held(d, at, keep) if (d, at) == (depth, pc) => {
                records[index].path.truncate(keep);
                records[index].place = Place::Operand(out);
            }
            Place::Local(d, i) if d == depth => {
                let binder = match held.parameters.get(i) {
                    Some(Parameter::Named(n)) => Binder::Name(*n),
                    Some(Parameter::Slot(_)) => Binder::Slot(i + 1),
                    None => continue,
                };
                project(
                    records,
                    index,
                    records[index].path.len(),
                    binder,
                    &held.expr,
                    out,
                );
            }
            _ => (),
        }
    }
}

pub(in crate::runtime::vm) fn matched(
    state: &mut Option<Box<State>>,
    depth: usize,
    out: usize,
    rhs: &Expr,
    bindings: &SymbolExprMap,
) {
    let Some(records) = marks(state) else { return };
    super::pattern::selected(records, depth, out, rhs, bindings);
    records.retain(|m| !matches!(m.place,Place::Arguments(d)|Place::Selection(d)|Place::SelectionInputs(d) if d==depth));
}

pub(super) fn lexical(
    records: &mut Vec<Mark>,
    depth: usize,
    out: usize,
    name: Symbol,
    at: Option<usize>,
    template: &Expr,
) {
    let start = records.len();
    for i in 0..start {
        if records[i].place == Place::Operand(out) {
            project(
                records,
                i,
                records[i].path.len(),
                Binder::Name(name),
                template,
                out,
            );
        }
    }
    for mark in &mut records[start..] {
        mark.place = Place::Template(depth, at);
    }
}

pub(in crate::runtime::vm) fn restore_arguments(
    state: &mut Option<Box<State>>,
    depth: usize,
    out: usize,
) {
    let Some(records) = marks(state) else { return };
    projection::resolve(records, depth, out);
    for m in records {
        if m.place == Place::Arguments(depth) {
            m.place = Place::Operand(out);
        }
    }
}
