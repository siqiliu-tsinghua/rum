//! A live match test has its own input position. Copy into the scheduled
//! tests, bind on a successful Bind, and retain the caller's original inputs
//! for retry. Guard arguments are guest evaluations of those same positions.
use super::binding::{Binder, project};
use super::*;
use crate::runtime::{
    SymbolExprMap, expr_as_symbol, is_system_symbol_name, sequence_items, strip_hold_pattern,
};
use rum_core::Symbol;

pub(in crate::runtime::vm) fn begin(
    state: &mut Option<Box<State>>,
    depth: usize,
    target: usize,
    rewrite: Option<&[usize]>,
) {
    let Some(records) = marks(state) else { return };
    records.retain(
        |m| !matches!(m.place,Place::Bound(d,_)|Place::Trial(d,_)|Place::Guard(d) if d==depth),
    );
    for i in 0..records.len() {
        let m = &records[i];
        let keep = match rewrite {
            Some(path) if m.place == Place::Result(depth) && m.path.ends_with(path) => {
                m.path.len() - path.len()
            }
            None if m.place == Place::Head(depth) => m.path.len(),
            None if matches!(m.place, Place::Arguments(d)|Place::SelectionInputs(d) if d==depth) => {
                m.path.len()
            }
            _ => continue,
        };
        let mut copy = m.clone();
        copy.path.truncate(keep);
        if m.place == Place::Head(depth) {
            copy.path.push(HEAD);
        }
        copy.place = Place::Trial(depth, target);
        records.push(copy);
    }
}

pub(in crate::runtime::vm) fn bind(
    state: &mut Option<Box<State>>,
    depth: usize,
    at: usize,
    name: Symbol,
    fresh: bool,
) {
    let Some(records) = marks(state) else { return };
    records.retain_mut(|m| {
        if m.place == Place::Bound(depth, name) && fresh {
            return false;
        }
        if m.place == Place::Trial(depth, at) {
            m.place = Place::Bound(depth, name);
            return fresh;
        }
        true
    });
}

pub(in crate::runtime::vm) fn predicate(state: &mut Option<Box<State>>, depth: usize, at: usize) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Trial(depth, at) {
                m.place = Place::Guard(depth);
                m.path.push(0);
            }
        }
    }
}

pub(in crate::runtime::vm) fn guard(
    state: &mut Option<Box<State>>,
    depth: usize,
    out: usize,
    test: &Expr,
    bindings: &SymbolExprMap,
) {
    let Some(records) = marks(state) else { return };
    let start = records.len();
    for i in 0..start {
        if let Place::Bound(d, name) = records[i].place {
            if d == depth && bindings.contains_key(&name) {
                project(
                    records,
                    i,
                    records[i].path.len(),
                    Binder::Name(name),
                    test,
                    out,
                );
            }
        }
    }
    for m in &mut records[start..] {
        m.place = Place::Guard(depth);
    }
}

pub(in crate::runtime::vm) fn evaluate(state: &mut Option<Box<State>>, depth: usize, out: usize) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Guard(depth) {
                m.place = Place::Operand(out);
            }
        }
    }
}

pub(in crate::runtime::vm) fn compact(state: &mut Option<Box<State>>, depth: usize, lhs: &Expr) {
    let Some(records) = marks(state) else { return };
    records.retain(|m| !matches!(m.place,Place::Bound(d,_) if d==depth));
    for i in 0..records.len() {
        let mut node = strip_hold_pattern(lhs);
        if records[i].place == Place::Head(depth) {
            let Expr::Call { head, .. } = node else {
                continue;
            };
            node = head;
        } else if records[i].place != Place::Arguments(depth) {
            continue;
        }
        let mut path = records[i].path.as_slice();
        while let Expr::Call { head, args } = node {
            if is_system_symbol_name(head, "Pattern") {
                if let Some(name) = args.first().and_then(expr_as_symbol) {
                    let mut copy = records[i].clone();
                    copy.path.truncate(path.len());
                    copy.place = Place::Bound(depth, *name);
                    records.push(copy);
                }
                break;
            }
            let Some((&arg, rest)) = path.split_last() else {
                break;
            };
            node = if arg == HEAD {
                head
            } else if let Some(next) = args.get(arg) {
                next
            } else {
                break;
            };
            path = rest;
        }
    }
}

pub(super) fn selected(
    records: &mut Vec<Mark>,
    depth: usize,
    slot: usize,
    rhs: &Expr,
    bindings: &SymbolExprMap,
) {
    for i in 0..records.len() {
        let Place::Bound(d, name) = records[i].place else {
            continue;
        };
        if d != depth {
            continue;
        }
        let Some(value) = bindings.get(&name) else {
            continue;
        };
        let path = &records[i].path;
        let (keep, element) = if sequence_items(value).is_some() {
            let Some((&child, rest)) = path.split_last() else {
                continue;
            };
            (rest.len(), Some(child))
        } else {
            (path.len(), None)
        };
        project(
            records,
            i,
            keep,
            Binder::Rule(name, bindings, element),
            rhs,
            slot,
        );
    }
    records.retain(|m| !matches!(m.place,Place::Bound(d,_)|Place::Trial(d,_) if d==depth));
}

// A retry receives the original suffix. Each of the active tests receives
// the selected part, the remainder or the whole input, as scheduled.
pub(in crate::runtime::vm) fn schedule(
    state: &mut Option<Box<State>>,
    depth: usize,
    at: usize,
    mut route: impl FnMut(Option<usize>, &mut dyn FnMut(usize, bool, Option<usize>)),
) {
    let Some(records) = marks(state) else { return };
    let start = records.len();
    for index in 0..start {
        if records[index].place != Place::Trial(depth, at) {
            continue;
        }
        let child = records[index].path.last().copied();
        route(child, &mut |to, remove, add| {
            let mut copy = records[index].clone();
            if remove {
                copy.path.pop();
            }
            copy.path.extend(add);
            copy.place = Place::Trial(depth, to);
            records.push(copy);
        });
    }
    // Only the consumed work item is dead. The first successor may reuse
    // the very same index, so exclude the appended records from removal.
    let mut i = 0;
    records.retain(|m| {
        let old = i < start;
        i += 1;
        !old || m.place != Place::Trial(depth, at)
    });
}
