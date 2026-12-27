//! Build private rows as borrowed tokens. They pass through the same
//! owner, identity, matcher and frozen-store checks as section 4.

use super::{Assignment, Bindings, Budget, Index, Kind, Node, Pending, Phase, Result, Tree};
use crate::runtime::session::binary_snapshot::{
    budget::ALLOCATION, validate::specificity, wire::MAX_ROWS,
};
use std::{cmp::Reverse, collections::BinaryHeap};

#[derive(Default)]
pub(super) struct Defaults<'a>(Vec<Option<Pending<'a>>>);

impl<'a> Defaults<'a> {
    pub(super) fn add<const VERSION: u16>(
        &mut self,
        assignment: Assignment<'_, 'a>,
        index: &Index<'_>,
        bindings: &Bindings,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        if self.0.len() == MAX_ROWS {
            return Err("too many private defaults");
        }
        let Assignment {
            owner,
            kind,
            delayed,
            lhs,
            rhs,
        } = assignment;
        let lhs = if kind == Kind::Own { &[] } else { lhs.0 };
        let mut tokens = budget.vec(lhs.len() + rhs.0.len())?;
        rewrite(lhs, &mut tokens, index, bindings, budget)?;
        // split_definition_rhs_guards flattens both branches of a binary
        // Condition. Peeling only the outer calls preserves subtree spans.
        let mut terms = 0usize;
        let mut rest = rhs.0;
        while !rest.is_empty() {
            budget.poll(Phase::Wrapper)?;
            if matches!(Tree(rest).call(), Some((h, _, 2)) if h.system(index) == Some("Condition"))
            {
                rest = &rest[2..];
                continue;
            }
            let tree = Tree::pop(&mut rest).ok_or("missing package rhs")?;
            rewrite(tree.0, &mut tokens, index, bindings, budget)?;
            terms += 1;
        }
        budget.push(
            &mut self.0,
            Some(Pending {
                owner,
                kind,
                delayed,
                tokens,
                guards: terms.checked_sub(1).ok_or("missing package rhs")?,
            }),
        )
    }

    pub(super) fn append<const VERSION: u16>(
        mut self,
        rows: &mut Vec<Pending<'a>>,
        owners: &mut [bool],
        index: &Index<'_>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        // Poll between insertions and extractions. Source ordinal breaks
        // ties, just as insertion after equal specificity does at runtime.
        type Order = Reverse<(usize, Kind, Reverse<usize>, usize)>;
        budget.slots::<Order>(self.0.len())?;
        let mut order = BinaryHeap::new();
        order
            .try_reserve_exact(self.0.len())
            .map_err(|_| ALLOCATION)?;
        let mut pending = Vec::new();
        for (n, row) in self.0.iter().enumerate() {
            budget.poll(Phase::Wrapper)?;
            let row = row.as_ref().ok_or("missing private default")?;
            let score = if row.kind == Kind::Own {
                0
            } else {
                let lhs = Tree::pop(&mut row.tokens.as_slice()).ok_or("missing package lhs")?;
                specificity(lhs, index, &mut pending, budget)?
            };
            order.push(Reverse((row.owner, row.kind, Reverse(score), n)));
        }
        budget.discard(pending)?;
        while let Some(Reverse((owner, _, _, n))) = order.pop() {
            budget.poll(Phase::Wrapper)?;
            owners[owner] = true;
            let row = self.0[n].take().ok_or("duplicate private default")?;
            budget.push(rows, row)?;
        }
        budget.discard(order.into_vec())?;
        budget.discard(self.0)
    }
}

fn rewrite<'a, const VERSION: u16>(
    source: &[Node<'a>],
    tokens: &mut Vec<Node<'a>>,
    index: &Index<'_>,
    bindings: &Bindings,
    budget: &Budget<VERSION>,
) -> Result<()> {
    for (n, &token) in source.iter().enumerate() {
        budget.poll(Phase::Relink)?;
        let next = match token {
            Node::Symbol(i) => Node::Symbol(bindings.get(i).map_or(i, |b| b.target)),
            Node::Call { .. } => {
                // A lexical binder can shadow a package label. Reject such
                // forms instead of substituting under an unexamined scope.
                let (head, mut args, arity) =
                    Tree(&source[n..]).call().ok_or("invalid package call")?;
                match head.system(index) {
                    Some("Module" | "Block" | "With" | "Function") => {
                        return Err("ambiguous package scope");
                    }
                    Some("Pattern") if arity == 2 => {
                        let name = Tree::pop(&mut args)
                            .and_then(Tree::symbol)
                            .ok_or("invalid package binder")?;
                        if bindings.get(name).is_some() {
                            return Err("ambiguous package binder");
                        }
                    }
                    _ => (),
                }
                token
            }
            _ => token,
        };
        tokens.push(next);
    }
    Ok(())
}
