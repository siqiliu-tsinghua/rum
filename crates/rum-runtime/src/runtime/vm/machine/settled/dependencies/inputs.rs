//! Only the active arguments of a returned residual participate in
//! revalidation. A condition inside a definition is handled separately
//! by observing actual guest reads, never by evaluating syntax again.
use super::*;
use crate::runtime::truthiness_symbol;

pub(super) fn at<'a>(mut value: &'a Expr, path: &[usize]) -> Option<&'a Expr> {
    for &index in path.iter().rev() {
        let Expr::Call { head, args } = value else {
            return None;
        };
        value = if index == HEAD {
            head
        } else {
            args.get(index)?
        };
    }
    Some(value)
}

// An active unresolved operand reached an ordinary fixed point. An
// applicable definition at that position must therefore have declined,
// or have appeared since preparation. A different position, even with
// the same spelling, supplies no evidence. Never run a matcher or guard
// here. A self binding is returned directly by push_unstable_symbol.
fn needs_proof(expr: &Expr, observed: &[Fact]) -> bool {
    observed.iter().any(|fact| match fact {
        Fact::Immediate(value) | Fact::Delayed(value) | Fact::Dynamic(Some(value)) => value != expr,
        Fact::Removed | Fact::Up(..) | Fact::Down(..) | Fact::Sub(..) => true,
        _ => false,
    })
}

pub(super) fn collect(
    s: &Session,
    value: &Expr,
    checking: Option<(&[Mark], usize)>,
) -> (Vec<Fact>, bool) {
    let mut pending = vec![(value, 0, HEAD, false)];
    let mut path = Vec::new();
    let mut facts = Vec::new();
    let mut prepared = true;
    while let Some((expr, level, index, inherited)) = pending.pop() {
        if level > 0 {
            path.truncate(level - 1);
            path.push(index);
        }
        let witness = checking.and_then(|(records, depth)| {
            records.iter().find(|m| {
                m.place == Place::SelectionInputs(depth) && path.iter().eq(m.path.iter().rev())
            })
        });
        let known = inherited || witness.is_some_and(|m| matches!(m.proof, Proof::Selection(_)));
        match expr {
            Expr::Call { head, args } => {
                let attrs = expr_as_symbol(head)
                    .map(|n| s.attribute_set_for_symbol(n))
                    .unwrap_or_default();
                pending.push((head.as_ref(), level + 1, HEAD, known));
                read(head, attrs, args, |i, arg| {
                    if matches!(arg, Expr::Call { .. } | Expr::Atom(Atom::Symbol(_))) {
                        pending.push((arg, level + 1, i, known));
                    }
                });
            }
            _ => (),
        }
        let start = facts.len();
        Snapshot::lookup(&mut facts, s, expr);
        if checking.is_some()
            && level > 0
            && !known
            && witness.is_none()
            && needs_proof(expr, &facts[start..])
        {
            prepared = false;
        }
    }
    (facts, prepared)
}

fn read<'a>(
    head: &Expr,
    attrs: AttributeSet,
    args: &'a [Expr],
    mut add: impl FnMut(usize, &'a Expr),
) {
    let name = expr_as_symbol(head)
        .filter(|n| n.is_system())
        .map(Symbol::name);
    match name {
        Some("If") if !args.is_empty() => add(0, &args[0]),
        Some("Which") => {
            for (i, pair) in args.chunks_exact(2).enumerate() {
                add(i * 2, &pair[0]);
                if truthiness_symbol(&pair[0]) != Some(false) {
                    break;
                }
            }
        }
        Some(logic @ ("And" | "Nand" | "Or" | "Nor")) => {
            let stop = matches!(logic, "Or" | "Nor");
            for (i, arg) in args.iter().enumerate() {
                add(i, arg);
                if truthiness_symbol(arg) == Some(stop) {
                    break;
                }
            }
        }
        _ => {
            for (i, arg) in args.iter().enumerate() {
                if !attrs.hold_attribute().holds_argument(i) {
                    add(i, arg)
                }
            }
        }
    }
}
