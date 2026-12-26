//! Borrowed counterparts of classify_tagged_definition and the UpSet
//! target walk. HoldPattern is transparent at different sites in each.

use super::{Budget, Index, Kind, Phase, Result, Tree};

pub(super) fn user_default(lhs: Tree<'_, '_>, index: &Index<'_>, protected: &[bool]) -> Result<()> {
    let target = lhs
        .call()
        .and_then(|(head, mut args, _)| {
            if head.system(index) != Some("Default") {
                return None;
            }
            let first = Tree::pop(&mut args)?;
            if first.system(index).is_some() {
                return None;
            }
            first.symbol()
        })
        .ok_or("invalid user default")?;
    if protected[target] {
        return Err("System or protected override");
    }
    Ok(())
}

fn strip<'a>(mut tree: Tree<'a, 'a>, index: &Index<'_>) -> Tree<'a, 'a> {
    while let Some((head, args, 1)) = tree.call() {
        if head.system(index) != Some("HoldPattern") {
            break;
        }
        tree = Tree(args);
    }
    tree
}

fn position(tree: Tree<'_, '_>) -> Option<usize> {
    tree.symbol().or_else(|| tree.call()?.0.symbol())
}

pub(super) fn matches(
    lhs: Tree<'_, '_>,
    owner: usize,
    kind: Kind,
    index: &Index<'_>,
    budget: &Budget,
) -> Result<bool> {
    let mut current = strip(lhs, index);
    while let Some((head, mut args, arity)) = current.call() {
        if head.system(index) == Some("Condition") && arity > 0 {
            current = strip(Tree::pop(&mut args).ok_or("missing condition")?, index);
            continue;
        }
        if kind == Kind::Down {
            return Ok(head.symbol() == Some(owner));
        }
        if kind == Kind::Sub {
            let mut base = head;
            while let Some((nested, ..)) = base.call() {
                base = nested;
            }
            return Ok(head.call().is_some() && base.symbol() == Some(owner));
        }
        if kind == Kind::Up && head.symbol() != Some(owner) {
            let mut base = head;
            while let Some((nested, ..)) = base.call() {
                base = nested;
            }
            if base.symbol() != Some(owner) {
                while let Some(arg) = Tree::pop(&mut args) {
                    budget.poll(Phase::Dispatch)?;
                    if position(arg) == Some(owner) {
                        return Ok(true);
                    }
                }
            }
        }
        break;
    }
    if kind == Kind::Up {
        let mut current = strip(lhs, index);
        while let Some((head, mut args, arity)) = current.call() {
            if head.system(index) == Some("Condition") && arity > 0 {
                current = Tree::pop(&mut args).ok_or("missing condition")?;
                continue;
            }
            while let Some(arg) = Tree::pop(&mut args) {
                budget.poll(Phase::Dispatch)?;
                if upset(arg, index) == Some(owner) {
                    return Ok(true);
                }
            }
            break;
        }
    }
    Ok(false)
}

fn upset(mut arg: Tree<'_, '_>, index: &Index<'_>) -> Option<usize> {
    while let Some((head, mut args, arity)) = arg.call() {
        match (head.system(index), arity) {
            (Some("Pattern"), 2) if Tree::pop(&mut args)?.symbol().is_some() => arg = Tree(args),
            (Some("Condition"), 2) | (Some("Optional"), 1 | 2) => arg = Tree::pop(&mut args)?,
            (Some("Blank"), 0 | 1) | (Some("BlankSequence" | "BlankNullSequence"), _) => {
                return None;
            }
            _ => return head.symbol(),
        }
    }
    arg.symbol()
}
