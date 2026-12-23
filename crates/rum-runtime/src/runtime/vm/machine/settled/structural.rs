//! Positions for ordinary operators which forward existing children. These
//! are transfers, never producers. Transforming a marked call itself (for
//! example reversing its arguments) does not mark the new call.
use super::*;
use crate::runtime::{
    compare_expr_canonical, expr_as_exact_integer, expr_as_symbol, is_system_symbol_name,
    list_items,
};
use rum_core::Symbol;

fn relation(name: &str) -> bool {
    matches!(
        name,
        "Equal" | "Unequal" | "Less" | "Greater" | "LessEqual" | "GreaterEqual"
    )
}

fn negation(m: &mut Mark, value: &Expr) -> Option<()> {
    if let Expr::Call { head, args } = value {
        if args.len() == 1 && is_system_symbol_name(head, "Not") {
            return (m.path.pop() == Some(0)).then_some(());
        }
        if args.len() == 2
            && expr_as_symbol(head).is_some_and(|n| n.is_system() && relation(n.name()))
        {
            return Some(());
        }
    }
    m.path.push(0);
    Some(())
}

// Count the non-list leaves preceding a selected argument, retaining
// its path *inside* the leaf. Work iteratively even for a deep list.
fn flattened(m: &mut Mark, value: &Expr) -> Option<usize> {
    let mut current = value;
    let mut pending = Vec::new();
    let mut offset = 0;
    while let Some(items) = list_items(current) {
        let index = m.path.pop()?;
        current = items.get(index)?;
        pending.extend(items[..index].iter());
        while let Some(previous) = pending.pop() {
            if let Some(children) = list_items(previous) {
                pending.extend(children.iter());
            } else {
                offset += 1;
            }
        }
    }
    Some(offset)
}

fn selected(items: &[Expr], index: usize, count: &Expr, take: bool) -> Option<usize> {
    let count = isize::try_from(expr_as_exact_integer(count)?).ok()?;
    let width = count.unsigned_abs();
    let rest = items.len().checked_sub(width)?;
    let range = match (take, count >= 0) {
        (true, true) => 0..width,
        (true, false) => rest..items.len(),
        (false, true) => width..items.len(),
        (false, false) => 0..rest,
    };
    range.contains(&index).then(|| index - range.start)
}

pub(super) fn project(m: &mut Mark, index: usize, name: Symbol, args: &[Expr]) -> Option<()> {
    let input = args.first()?;
    match (name.name(), args.len()) {
        ("Not", 1) => return negation(m, input),
        (n, 2) if relation(n) => {
            m.path.push(index);
            return Some(());
        }
        ("Last", 1 | 2) => {
            if let Expr::Call { head, args } = input {
                if let Some(last) = args.len().checked_sub(1) {
                    return (index == 0
                        && m.path.pop() == Some(last)
                        && (!is_system_symbol_name(head, "Association")
                            || m.path.pop() == Some(1)))
                    .then_some(());
                }
            }
            return (index == 1).then_some(());
        }
        ("Flatten", 1) if list_items(input).is_some() => {
            let offset = flattened(m, input)?;
            m.path.push(offset);
            return Some(());
        }
        ("Join", _) if args.iter().all(|arg| list_items(arg).is_some()) => {
            let offset = args[..index]
                .iter()
                .filter_map(list_items)
                .map(<[Expr]>::len)
                .sum::<usize>();
            let child = m.path.last_mut()?;
            *child = child.checked_add(offset)?;
            return Some(());
        }
        _ => (),
    }
    let Expr::Call { args: items, .. } = input else {
        return None;
    };
    if index == 1 && args.len() == 2 && matches!(name.name(), "Append" | "Prepend") {
        m.path.push(if name.name() == "Append" {
            items.len()
        } else {
            0
        });
        return Some(());
    }
    if index != 0 {
        return None;
    }
    let child = m.path.last_mut()?;
    if *child >= items.len() {
        return None;
    }
    *child = match (name.name(), args.len()) {
        ("Append", 2) => *child,
        ("Prepend", 2) => *child + 1,
        ("Reverse", 1) => items.len() - 1 - *child,
        ("Rest", 1) => child.checked_sub(1)?,
        ("Most", 1) if *child + 1 < items.len() => *child,
        ("Take" | "Drop", 2) => selected(items, *child, &args[1], name.name() == "Take")?,
        ("Sort", 1) if list_items(input).is_some() => {
            // Stable rank. Equal siblings still have separate positions.
            items
                .iter()
                .enumerate()
                .filter(|(i, item)| {
                    compare_expr_canonical(item, &items[*child])
                        .then_with(|| i.cmp(child))
                        .is_lt()
                })
                .count()
        }
        _ => return None,
    };
    Some(())
}
