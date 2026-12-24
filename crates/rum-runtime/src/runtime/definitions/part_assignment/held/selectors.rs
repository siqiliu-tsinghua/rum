//! Route by containers actually reached, not by siblings elsewhere in a list.
//! Legacy structural targets still support heads and negative List indices.
use super::*;
use plan::Entry;

pub(super) fn keyed(selector: &Expr) -> bool {
    plan::selector_key(selector).is_some()
        || matches!(selector, Expr::Call {head, args} if is_system_symbol_name(head, "List")
            && args.first().is_some_and(|item| plan::selector_key(item).is_some()))
}

pub(super) fn grouped(selector: &Expr) -> bool {
    is_system_symbol_name(selector, "All")
        || matches!(selector, Expr::Call{head,..} if is_system_symbol_name(head, "List") || is_system_symbol_name(head, "Span"))
}

enum Members<'a> {
    Items(&'a [Expr]),
    Range(usize, isize, usize),
}

fn members<'a>(selector: &'a Expr, len: usize) -> Result<Option<Members<'a>>, ()> {
    if is_system_symbol_name(selector, "All") {
        return Ok(Some(Members::Range(0, 1, len)));
    }
    if let Expr::Call { head, args } = selector {
        if is_system_symbol_name(head, "List") {
            return Ok(Some(Members::Items(args)));
        }
        if is_system_symbol_name(head, "Span") {
            return Ok(
                held_span(selector, len)?.map(|(start, step, n)| Members::Range(start, step, n))
            );
        }
    }
    Ok(Some(Members::Items(std::slice::from_ref(selector))))
}

impl Members<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Items(items) => items.len(),
            Self::Range(_, _, n) => *n,
        }
    }

    fn position(&self, i: usize, len: usize) -> Option<usize> {
        match self {
            Self::Items(items) => {
                normalize_structural_arg_position(expr_as_signed_isize(&items[i])?, len)
            }
            Self::Range(start, step, _) => {
                start.checked_add_signed(step.checked_mul(isize::try_from(i).ok()?)?)
            }
        }
    }
}

pub(super) fn reaches_association(
    budget: &mut Budget<'_>,
    mut current: &Expr,
    selectors: &[Expr],
) -> Result<bool, EvalError> {
    let mut pending = Vec::new();
    let mut remaining = selectors;
    loop {
        if has_association_head(current) {
            return Ok(true);
        }
        if let (Expr::Call { args, .. }, [first, rest @ ..]) = (current, remaining) {
            if !rest.is_empty() {
                if let Some(i) = expr_as_signed_isize(first) {
                    if let Some(slot) = normalize_structural_arg_position(i, args.len()) {
                        current = &args[slot];
                        remaining = rest;
                        if rest.len() % POLL_STRIDE == 0 {
                            budget.poll()?;
                        }
                        continue;
                    }
                } else if let Ok(Some(group)) = members(first, args.len()) {
                    for i in 0..group.len() {
                        if i % POLL_STRIDE == 0 {
                            budget.poll()?;
                        }
                        if let Some(child) = group.position(i, args.len()).and_then(|p| args.get(p))
                        {
                            if has_association_head(child) {
                                return Ok(true);
                            }
                            if rest.len() > 1 && matches!(child, Expr::Call { .. }) {
                                budget.push(&mut pending, (child, rest))?;
                            }
                        }
                    }
                }
            }
        }
        let Some((child, tail)) = pending.pop() else {
            return Ok(false);
        };
        current = child;
        remaining = tail;
    }
}

pub(super) fn slots<'a>(
    budget: &mut Budget<'_>,
    container: &'a Expr,
    args: &'a [Expr],
    rules: Option<&[Entry<'a>]>,
    selector: &'a Expr,
) -> Result<Vec<usize>, Failure> {
    let len = rules.map_or(args.len(), <[_]>::len);
    let invalid = || Failure::Invalid(format!("invalid Part selector {selector}"));
    let bounds = || Failure::Bounds(selector.clone(), container.clone());
    let members = members(selector, len)
        .map_err(|_| invalid())?
        .ok_or_else(bounds)?;
    let mut slots = Vec::new();
    budget.reserve(&mut slots, members.len())?;
    let mut keyed = None;
    for i in 0..members.len() {
        if i % POLL_STRIDE == 0 {
            budget.poll()?;
        }
        let slot = match members {
            Members::Range(..) => members.position(i, len).ok_or_else(bounds)?,
            Members::Items(items) => {
                let item = &items[i];
                if let Some(entries) = rules {
                    let key = plan::selector_key(item).is_some();
                    if keyed.replace(key).is_some_and(|previous| previous != key) {
                        return Err(invalid());
                    }
                    plan::association_slot(budget, entries, container, item, false)?.0
                } else {
                    let index = plan::positive(item).ok_or_else(|| Failure::list_selector(item))?;
                    if index >= len {
                        return Err(Failure::Bounds(item.clone(), container.clone()));
                    }
                    index
                }
            }
        };
        slots.push(slot);
    }
    Ok(slots)
}
