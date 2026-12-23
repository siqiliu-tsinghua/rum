//! Carry the *input indices* through the same splice, flatten, stable
//! sort order as user_arguments and general_call. In particular a sorted
//! pattern is not evidence for where the original arguments came from.
use super::*;
use crate::runtime::{
    Attribute, AttributeSet, call_items_with_head, compare_expr_canonical, expr_as_symbol,
    sequence_items,
};

pub(super) struct Element<'a> {
    slot: usize,
    sequence: Option<usize>,
    flat: Option<usize>,
    pub(super) value: &'a Expr,
}

impl Element<'_> {
    pub(super) fn position(&self, mark: &Mark) -> Option<usize> {
        if mark.place != Place::Operand(self.slot) {
            return None;
        }
        let mut n = mark.path.len();
        for index in self.sequence.into_iter().chain(self.flat) {
            n = n.checked_sub(1)?;
            if mark.path[n] != index {
                return None;
            }
        }
        Some(n)
    }
}

pub(in crate::runtime::vm::machine) fn inline_arguments(
    state: &mut Option<Box<State>>,
    s: &Session,
    first: usize,
    head: &Expr,
    args: &[Expr],
) {
    let Some(records) = marks(state) else { return };
    let in_range = |m: &Mark| matches!(m.place,Place::Operand(i) if i>=first);
    if !records.iter().any(in_range) {
        return;
    }
    let attrs = expr_as_symbol(head)
        .filter(|n| !n.is_system())
        .map_or_else(AttributeSet::default, |n| s.attribute_set_for_symbol(n));
    // call_resolved_unary alone admits a SequenceHold user callback.
    let splice = args.len() != 1 || !attrs.sequence_hold();
    let flat = attrs.contains(Attribute::Flat);
    let sort = attrs.contains(Attribute::Orderless);
    if !flat && !sort && (!splice || !args.iter().any(|a| sequence_items(a).is_some())) {
        return;
    }
    let items = elements(first, head, args, splice, flat, sort);
    records.retain_mut(|m| {
        if !in_range(m) {
            return true;
        }
        for (i, entry) in items.iter().enumerate() {
            if let Some(n) = entry.position(m) {
                m.path.truncate(n);
                m.place = Place::Operand(first + i);
                return true;
            }
        }
        false
    });
}

pub(super) fn elements<'a>(
    first: usize,
    head: &Expr,
    args: &'a [Expr],
    splice: bool,
    flat: bool,
    sort: bool,
) -> Vec<Element<'a>> {
    let mut items = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        let slot = first + i;
        let mut add = |sequence, value| {
            if let Some(children) = flat.then(|| call_items_with_head(value, head)).flatten() {
                for (index, child) in children.iter().enumerate() {
                    items.push(Element {
                        slot,
                        sequence,
                        flat: Some(index),
                        value: child,
                    });
                }
            } else {
                items.push(Element {
                    slot,
                    sequence,
                    flat: None,
                    value,
                });
            }
        };
        if let Some(children) = splice.then(|| sequence_items(arg)).flatten() {
            for (index, child) in children.iter().enumerate() {
                add(Some(index), child);
            }
        } else {
            add(None, arg);
        }
    }
    if sort {
        items.sort_by(|a, b| compare_expr_canonical(a.value, b.value));
    }
    items
}
