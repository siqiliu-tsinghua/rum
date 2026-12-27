//! The held grammar is intentionally narrower than assignment syntax.
//! Only positions known to be inert can bypass LHS preparation.

use super::{
    Attribute, AttributeSet, Binding, Bindings, Budget, Index, Kind, Node, Phase, Result, Tree,
};

pub(super) fn literal<const VERSION: u16>(
    tree: Tree<'_, '_>,
    index: &Index<'_>,
    budget: &Budget<VERSION>,
) -> Result<bool> {
    let mut rest = tree.0;
    while let Some((token, tail)) = rest.split_first() {
        budget.poll(Phase::Wrapper)?;
        rest = match token {
            Node::Number(_) | Node::String(_) => tail,
            Node::Symbol(_) if constant(Tree(rest), index) => tail,
            Node::Call { .. } if Tree(tail).system(index) == Some("List") => &tail[1..],
            _ => return Ok(false),
        };
    }
    Ok(true)
}

#[inline]
fn constant(tree: Tree<'_, '_>, index: &Index<'_>) -> bool {
    matches!(tree.system(index), Some("True" | "False" | "Null"))
}

#[inline]
fn items<'tree, 'a>(tree: Tree<'tree, 'a>, index: &Index<'_>) -> &'tree [Node<'a>] {
    match tree.call() {
        Some((head, args, _)) if head.system(index) == Some("List") => args,
        _ => tree.0,
    }
}

pub(super) fn attributes<const VERSION: u16>(
    lhs: Tree<'_, '_>,
    rhs: Tree<'_, '_>,
    index: &Index<'_>,
    bindings: &mut Bindings,
    budget: &Budget<VERSION>,
) -> Result<()> {
    let mut attributes = AttributeSet::empty();
    let mut specs = items(rhs, index);
    while let Some(spec) = Tree::pop(&mut specs) {
        budget.poll(Phase::Wrapper)?;
        let name = match spec.0 {
            [Node::String(name)] => Some(*name),
            _ => spec.system(index),
        };
        attributes.insert(
            name.and_then(Attribute::parse_name)
                .ok_or("dynamic package attributes")?,
        );
    }
    // Symbol targets can be nested lists, unlike the attribute spec.
    let mut targets = lhs.0;
    let mut any = false;
    while !targets.is_empty() {
        budget.poll(Phase::Wrapper)?;
        let start = targets;
        let target = Tree::pop(&mut targets).ok_or("invalid package attribute target")?;
        if matches!(target.call(), Some((h, ..)) if h.system(index) == Some("List")) {
            targets = &start[2..];
            continue;
        }
        let b = bindings.writable(target.symbol().ok_or("invalid package attribute target")?)?;
        // Keep the registration-time state for later grammar checks.
        // Only private defaults are installed here. Live export attributes
        // come from section 5, including a subsequent clear.
        any = true;
        for attr in attributes.iter() {
            b.attributes.insert(attr);
        }
    }
    if attributes.is_empty() || !any {
        return Err("empty package attribute declaration");
    }
    Ok(())
}

// Ordinary preparation can normalize arguments even without evaluating
// the rule body. Only reconstruct LHSs whose order and shape are fixed.
#[inline]
fn changes_arguments(b: Binding) -> bool {
    [Attribute::Orderless, Attribute::Flat, Attribute::Listable]
        .into_iter()
        .any(|a| b.attributes.contains(a))
}

#[inline]
fn static_type(t: Tree<'_, '_>, index: &Index<'_>, bindings: &Bindings) -> bool {
    matches!(
        t.system(index),
        Some("Integer" | "Rational" | "String" | "Symbol" | "List" | "Real" | "Complex")
    ) || t
        .symbol()
        .and_then(|i| bindings.get(i))
        .is_some_and(|b| b.private && !b.own)
}

pub(super) fn target<const VERSION: u16>(
    mut lhs: Tree<'_, '_>,
    index: &Index<'_>,
    bindings: &Bindings,
    budget: &Budget<VERSION>,
) -> Result<(usize, Kind)> {
    if let Some(i) = lhs.symbol() {
        return Ok((i, Kind::Own));
    }
    let mut held = false;
    while let Some((head, mut args, n)) = lhs.call() {
        budget.poll(Phase::Wrapper)?;
        match (head.system(index), n) {
            (Some("Condition"), 2) | (Some("HoldPattern"), 1) => {
                held |= n == 1;
                lhs = Tree::pop(&mut args).ok_or("missing package lhs")?;
            }
            _ => break,
        }
    }
    let mut kind = Kind::Down;
    while let Some((head, args, _)) = lhs.call() {
        budget.poll(Phase::Wrapper)?;
        patterns(args, !held && kind == Kind::Sub, index, bindings, budget)?;
        if let Some(i) = head.symbol() {
            // A subvalue's computed head can run an earlier rule.
            if bindings
                .get(i)
                .is_some_and(|b| changes_arguments(b) || (kind == Kind::Sub && b.rule))
            {
                return Err("dynamic package lhs");
            }
            return Ok((i, kind));
        }
        kind = Kind::Sub;
        lhs = head;
    }
    Err("unsupported package lhs")
}

fn patterns<const VERSION: u16>(
    args: &[Node<'_>],
    computed_head: bool,
    index: &Index<'_>,
    bindings: &Bindings,
    budget: &Budget<VERSION>,
) -> Result<()> {
    let mut pending = budget.stack();
    let mut rest = args;
    loop {
        while let Some(tree) = Tree::pop(&mut rest) {
            budget.poll(Phase::Wrapper)?;
            let Some((head, mut children, n)) = tree.call() else {
                if matches!(tree.0, [Node::Symbol(_)]) && !constant(tree, index) {
                    return Err("dynamic package lhs");
                }
                continue;
            };
            // An unheld computed head goes through ordinary evaluation.
            // There even a binder name or predicate can acquire a value.
            match (head.system(index), n) {
                (Some("Pattern"), 2) if !computed_head => {
                    let name = Tree::pop(&mut children)
                        .and_then(Tree::symbol)
                        .ok_or("invalid package pattern")?;
                    if bindings.get(name).is_some() || index.get(name)?.0 == super::SYSTEM_CONTEXT {
                        return Err("ambiguous package binder");
                    }
                }
                (Some("Blank" | "BlankSequence" | "BlankNullSequence"), 0) => continue,
                (Some("Blank" | "BlankSequence" | "BlankNullSequence"), 1) => {
                    // The type is an active pattern position. A name
                    // such as x_seed may depend on a previous own value.
                    if !static_type(Tree(children), index, bindings) {
                        return Err("dynamic package lhs");
                    }
                    continue;
                }
                (Some("Condition" | "PatternTest"), 2) if !computed_head => {
                    children = Tree::pop(&mut children).ok_or("invalid package pattern")?.0;
                }
                (Some("List" | "Alternatives"), _)
                | (Some("Optional" | "Except" | "Repeated" | "RepeatedNull"), 1 | 2) => (),
                // Private constructor heads have no prior definitions.
                (None, _)
                    if head
                        .symbol()
                        .and_then(|i| bindings.get(i))
                        .is_some_and(|b| {
                            b.private && !b.own && !b.rule && !changes_arguments(b)
                        }) => {}
                _ => return Err("dynamic package lhs"),
            }
            if !rest.is_empty() {
                pending.push(rest)?;
            }
            rest = children;
        }
        let Some(next) = pending.pop() else {
            return Ok(());
        };
        rest = next;
    }
}
