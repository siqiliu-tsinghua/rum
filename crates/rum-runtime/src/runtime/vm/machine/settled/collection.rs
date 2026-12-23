//! Preserve the origin at the selected node, whether the walk uses a
//! prepared blank, schedules a full matcher, or evaluates a rule RHS.
use super::*;
use crate::runtime::{SymbolExprMap, tree_walkers::PostOrderPathTraversal};

pub(in crate::runtime::vm) fn start(state: &mut Option<Box<State>>, depth: usize, base: usize) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Operand(base) {
                m.place = Place::Collection(depth);
            }
        }
        discard(state, base);
    }
}

pub(in crate::runtime::vm) fn node(
    state: &mut Option<Box<State>>,
    depth: usize,
    walker: &PostOrderPathTraversal,
    path: Option<usize>,
    output: usize,
    test: Option<usize>,
) {
    let Some(records) = marks(state) else { return };
    if test.is_some() {
        records.retain(|m| !matches!(m.place, Place::Bound(d,_) | Place::Trial(d,_) if d == depth));
    }
    if !records.iter().any(|m| m.place == Place::Collection(depth)) {
        return;
    }
    let Some(position) = walker.argument_path(path) else {
        return;
    };
    for i in 0..records.len() {
        let m = &records[i];
        if m.place != Place::Collection(depth) {
            continue;
        }
        let Some(keep) = m.path.len().checked_sub(position.len()) else {
            continue;
        };
        if !m.path[keep..]
            .iter()
            .copied()
            .eq(position.iter().map(|j| j.unwrap_or(HEAD)))
        {
            continue;
        }
        let mut copy = m.clone();
        copy.path.truncate(keep);
        copy.place = match test {
            Some(index) => Place::Trial(depth, index),
            None => {
                copy.path.push(output);
                Place::Result(depth)
            }
        };
        records.push(copy);
    }
}

pub(in crate::runtime::vm) fn rhs(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    expr: &Expr,
    bindings: &SymbolExprMap,
) {
    let Some(records) = marks(state) else { return };
    pattern::selected(records, depth, slot, expr, bindings);
    for m in records {
        if m.place == Place::Operand(slot) {
            m.place = Place::Guard(depth);
        }
    }
}

pub(in crate::runtime::vm) fn finish(state: &mut Option<Box<State>>, depth: usize, slot: usize) {
    if let Some(records) = marks(state) {
        records.retain(|m| !matches!(m.place, Place::Bound(d,_) | Place::Trial(d,_) | Place::Collection(d) if d == depth));
    }
    take_result(state, depth, slot);
}
