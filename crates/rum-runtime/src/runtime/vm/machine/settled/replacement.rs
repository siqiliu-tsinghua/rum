//! A rule transforms just the matching subtree. Other completed operands
//! retain their positions unless rebuilding the parent splices a Sequence.
use super::*;
use crate::runtime::SymbolExprMap;

pub(in crate::runtime::vm) const HEAD_INDEX: usize = HEAD;

// An immediate rule can itself contain an evaluated failure. A delayed
// RHS is newly forced, and a freshly substituted binding below has its
// own transfer from the selected target.
pub(in crate::runtime::vm) fn rules(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    rules: &Expr,
) {
    use crate::runtime::{is_system_symbol_name, list_items};
    let Some(records) = marks(state) else { return };
    for m in records {
        if m.place != Place::Operand(slot) {
            continue;
        }
        let (i, rule) = if let Some(items) = list_items(rules) {
            let Some(i) = m.path.pop() else { continue };
            let Some(item) = items.get(i) else { continue };
            (i, item)
        } else {
            (0, rules)
        };
        if matches!(rule, Expr::Call{head,..} if is_system_symbol_name(head,"Rule"))
            && m.path.pop() == Some(1)
        {
            m.place = Place::Template(depth, Some(i));
        }
    }
}

pub(in crate::runtime::vm) fn replace(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    path: &[usize],
    rule_index: usize,
    rhs: &Expr,
    bindings: &SymbolExprMap,
) {
    let Some(records) = marks(state) else { return };
    records.retain_mut(|m| {
        if m.place != Place::Result(depth) {
            return true;
        }
        if m.path.ends_with(path) {
            m.path.truncate(m.path.len() - path.len());
            m.place = Place::Arguments(depth);
            true
        } else {
            // A rule changing the selector or target invalidates the
            // enclosing failed call even when the replacement is equal.
            !path.ends_with(&m.path)
        }
    });
    for i in 0..records.len() {
        if records[i].place == Place::Template(depth, Some(rule_index)) {
            let mut copy = records[i].clone();
            copy.place = Place::Operand(slot);
            records.push(copy);
        }
    }
    matched(state, depth, slot, rhs, bindings);
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Operand(slot) {
                m.path.extend(path);
                m.place = Place::Result(depth);
            }
        }
    }
}

pub(in crate::runtime::vm) fn splice(
    state: &mut Option<Box<State>>,
    depth: usize,
    path: &[usize],
    offsets: &[(usize, bool)],
) {
    let Some(records) = marks(state) else { return };
    records.retain_mut(|m| {
        if m.place != Place::Result(depth) || !m.path.ends_with(path) {
            return true;
        }
        let Some(at) = (m.path.len() - path.len()).checked_sub(1) else {
            return true;
        };
        let Some(&(start, spliced)) = offsets.get(m.path[at]) else {
            return true;
        };
        if spliced {
            let Some(child) = at.checked_sub(1) else {
                return false;
            };
            if m.path[child] == HEAD {
                return false;
            }
            m.path[child] += start;
            m.path.remove(at);
        } else {
            m.path[at] = start;
        }
        true
    });
}
