//! Definition checks on borrowed prefix records. No lookup constructs a
//! Symbol, including the canonical names used for alpha equivalence.

use super::budget::{ALLOCATION, Budget, Phase};
use super::rows::{Kind, Pending};
use super::symbols::Index;
use super::values::Node;
use super::{Result, SYSTEM_CONTEXT};
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, Hasher};

mod targets;
mod term;
use term::Term;

#[derive(Clone, Copy)]
pub(super) struct Tree<'a, 'wire>(pub(super) &'a [Node<'wire>]);

impl<'a, 'wire> Tree<'a, 'wire> {
    #[inline]
    pub(super) fn pop(forest: &mut &'a [Node<'wire>]) -> Option<Self> {
        let (tree, rest) = forest.split_at_checked(forest.first()?.span())?;
        *forest = rest;
        Some(Self(tree))
    }

    #[inline]
    pub(super) fn symbol(self) -> Option<usize> {
        match self.0.first()? {
            Node::Symbol(i) => Some(*i),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn call(self) -> Option<(Self, &'a [Node<'wire>], usize)> {
        let (Node::Call { arity, .. }, mut args) = self.0.split_first()? else {
            return None;
        };
        Some((Self::pop(&mut args)?, args, *arity))
    }

    #[inline]
    pub(super) fn system<'s>(self, index: &Index<'s>) -> Option<&'s str> {
        let &(context, name, _) = index.keys.get(self.symbol()?)?;
        (context == SYSTEM_CONTEXT).then_some(name)
    }
}

// A proof of validation travels with the rows to the sealed store.
pub(super) struct Checked<'a>(Vec<Pending<'a>>);

impl<'a> Checked<'a> {
    #[inline]
    pub(super) fn into_rows(self) -> Vec<Pending<'a>> {
        self.0
    }
}

pub(super) fn definitions<'a, const VERSION: u16>(
    rows: Vec<Pending<'a>>,
    index: &Index<'a>,
    protected: &[bool],
    budget: &Budget<VERSION>,
) -> Result<Checked<'a>> {
    let mut names = budget.vec(index.keys.len())?;
    names.resize(index.keys.len(), (0usize, 0usize));
    let mut order = Dispatch::default();
    type Key = (usize, Kind, u64);
    type Bucket<'a> = Vec<Vec<Node<'a>>>;
    let mut keys: HashMap<Key, Bucket<'_>> = HashMap::new();
    budget.table::<(Key, Bucket<'_>)>(rows.len())?;
    keys.try_reserve(rows.len()).map_err(|_| ALLOCATION)?;
    for (number, row) in rows.iter().enumerate() {
        budget.poll(Phase::Dispatch)?;
        let owner = row.owner;
        let system = index.get(owner)?.0 == SYSTEM_CONTEXT;
        if !system && protected[owner] {
            return Err("protected definition");
        }
        if row.kind == Kind::Own {
            continue;
        }
        let mut rest = row.tokens.as_slice();
        let lhs = Tree::pop(&mut rest).ok_or("missing rule lhs")?;
        Tree::pop(&mut rest).ok_or("missing rule rhs")?;
        if system {
            targets::user_default(lhs, index, protected)?;
        }
        order.rule(owner, row.kind, lhs, system, index, budget)?;
        let identity = normalize(lhs, rest, index, &mut names, number + 1, budget)?;
        // Hash and compare explicitly. One rule can contain almost a
        // million nodes, even if this group has only two entries.
        let mut hash = keys.hasher().build_hasher();
        for token in &identity {
            budget.poll(Phase::Identity)?;
            token.hash(&mut hash);
        }
        let collisions = keys.entry((owner, row.kind, hash.finish())).or_default();
        'candidate: for earlier in collisions.iter() {
            budget.poll(Phase::Identity)?;
            if earlier.len() != identity.len() {
                continue;
            }
            for (a, b) in earlier.iter().zip(&identity) {
                budget.poll(Phase::Identity)?;
                if a != b {
                    continue 'candidate;
                }
            }
            return Err("duplicate rule identity");
        }
        budget.push(collisions, identity)?;
    }
    Ok(Checked(rows))
}

// Walk the same selected children as definition_specificity. The maximum
// score is four times the expanded node count.
pub(super) fn specificity<'a, const VERSION: u16>(
    lhs: Tree<'a, 'a>,
    index: &Index<'a>,
    pending: &mut Vec<&'a [Node<'a>]>,
    budget: &Budget<VERSION>,
) -> Result<usize> {
    score(lhs, index, pending, budget)
}

// Both input streams group rules by (owner, kind). Within each group
// equal scores keep their original order. System defaults are unsorted.
pub(super) struct Dispatch<'a, K, Item> {
    last: Option<(K, Kind, usize)>,
    pending: Vec<&'a [Item]>,
}

impl<K, Item> Default for Dispatch<'_, K, Item> {
    fn default() -> Self {
        Self {
            last: None,
            pending: Vec::new(),
        }
    }
}

impl<'a, K: Copy + Eq, Item> Dispatch<'a, K, Item> {
    fn rule<T: Term<'a, Key = K, Item = Item>, const VERSION: u16>(
        &mut self,
        owner: T::Key,
        kind: Kind,
        lhs: T,
        system: bool,
        index: &T::Symbols,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        if !targets::matches(lhs, owner, kind, index, budget)? {
            return Err("frozen lhs does not match definition owner or kind");
        }
        if !system {
            let score = score(lhs, index, &mut self.pending, budget)?;
            if self.last.is_some_and(|(key, group, previous)| {
                key == owner && group == kind && previous < score
            }) {
                return Err("invalid definition dispatch order");
            }
            self.last = Some((owner, kind, score));
        }
        Ok(())
    }
}

// Validate each live rule as soon as its value walk has established the
// node and depth bounds. Invalid metadata must not mask a malformed rule.
pub(super) type Order<'a> = Dispatch<'a, super::Symbol, super::Expr>;

impl<'a> Order<'a> {
    pub(super) fn validate<const VERSION: u16>(
        &mut self,
        row: &super::rows::Row<'a>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        match (row.kind, row.lhs) {
            (Kind::Own, None) => Ok(()),
            (Kind::Own, Some(_)) => Err("unexpected own lhs"),
            (_, None) => Err("missing rule lhs"),
            (kind, Some(lhs)) => {
                self.rule(*row.owner, kind, lhs, row.owner.is_system(), &(), budget)
            }
        }
    }
}

fn score<'a, T: Term<'a>, const VERSION: u16>(
    lhs: T,
    index: &T::Symbols,
    pending: &mut Vec<&'a [T::Item]>,
    budget: &Budget<VERSION>,
) -> Result<usize> {
    let mut score = 0;
    budget.push(pending, lhs.slice())?;
    while let Some(mut forest) = pending.pop() {
        while let Some(tree) = T::pop(&mut forest) {
            budget.poll(Phase::Dispatch)?;
            let Some((head, mut args, arity)) = tree.call() else {
                score += 4;
                continue;
            };
            let (children, rest) = match head.system(index) {
                Some("Pattern") if arity == 2 => {
                    T::pop(&mut args);
                    (args, &[][..])
                }
                Some("Blank") => {
                    score += if arity == 0 { 1 } else { 2 };
                    continue;
                }
                Some(
                    name @ ("Optional" | "Repeated" | "RepeatedNull" | "Condition" | "PatternTest"),
                ) if arity != 0 => {
                    score += usize::from(matches!(name, "Condition" | "PatternTest"));
                    (
                        T::pop(&mut args).ok_or("missing call argument")?.slice(),
                        &[][..],
                    )
                }
                _ => {
                    score += 3;
                    tree.children(head, args)
                }
            };
            if !forest.is_empty() {
                budget.push(pending, forest)?;
            }
            if !rest.is_empty() {
                budget.push(pending, rest)?;
            }
            forest = children;
        }
    }
    Ok(score)
}

// Row stamps avoid clearing a symbol-sized map for each rule. Symbols in
// the literal Pattern`pN namespace must still compare equal to the canonical
// substitutions of the same spelling. Virtual indices never reach the wire.
fn normalize<'a, const VERSION: u16>(
    lhs: Tree<'a, 'a>,
    guards: &'a [Node<'a>],
    index: &Index<'a>,
    names: &mut [(usize, usize)],
    stamp: usize,
    budget: &Budget<VERSION>,
) -> Result<Vec<Node<'a>>> {
    let mut ordinal = 0;
    let mut rest = lhs.0;
    while !rest.is_empty() {
        budget.poll(Phase::Dispatch)?;
        if let Some((head, mut args, 2)) = Tree(rest).call() {
            if head.system(index) == Some("Pattern") {
                let name = Tree::pop(&mut args).ok_or("missing pattern name")?;
                if let Some(i) = name.symbol() {
                    if names[i].0 != stamp {
                        ordinal += 1;
                        names[i] = (stamp, names.len() + ordinal);
                    }
                }
                rest = args;
                continue;
            }
        }
        rest = &rest[1..];
    }
    let mut identity = budget.vec(lhs.0.len() + guards.len())?;
    for &token in lhs.0.iter().chain(guards) {
        budget.poll(Phase::Dispatch)?;
        identity.push(match token {
            Node::Symbol(i) if names[i].0 == stamp => Node::Symbol(names[i].1),
            Node::Symbol(i) => {
                if let ("Pattern`", name, 0) = index.get(i)? {
                    if let Some(n) = name
                        .strip_prefix('p')
                        .filter(|s| !s.starts_with('0'))
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|&n| n <= names.len())
                    {
                        Node::Symbol(names.len() + n)
                    } else {
                        token
                    }
                } else {
                    token
                }
            }
            _ => token,
        });
    }
    Ok(identity)
}
