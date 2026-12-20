//! Iterative comparison with one table for the whole remaining graph.

use std::collections::HashSet;
use std::slice;
use std::sync::Arc;

use super::super::FastBuildHasher;
#[cfg(test)]
use super::tests;
use super::{Expr, atoms};

struct Pairs {
    shared_left: bool,
    shared_right: bool,
    visited: HashSet<(usize, usize), FastBuildHasher>,
}

impl Pairs {
    #[inline]
    fn needs_comparison<T>(&mut self, a: &Arc<T>, b: &Arc<T>) -> bool {
        if Arc::ptr_eq(a, b) {
            return false;
        }
        // Two unique edges can only be revisited through their parents.
        let left = Arc::strong_count(a) > 1;
        let right = Arc::strong_count(b) > 1;
        if !left && !right {
            return true;
        }
        // Avoid filling the table for a DAG vs an expanded tree. Both inputs
        // need sharing for a pair to recur, possibly at different levels.
        // External owners can only make us start recording earlier.
        self.shared_left |= left;
        self.shared_right |= right;
        if !self.shared_left || !self.shared_right {
            return true;
        }
        // The roots keep all Expr and Vec<Expr> allocations alive and
        // distinct. A head and an argument vector can be shared separately.
        self.visited
            .insert((Arc::as_ptr(a) as usize, Arc::as_ptr(b) as usize))
    }
}

// Every first visit schedules the full comparison. Even when a later edge
// reaches a pending pair, we cannot return true until all pending work has
// succeeded. Keep sibling tails together so width doesn't grow the stack.
// Inlining here reserves Pending storage even for ordinary tree comparisons.
#[inline(never)]
pub(super) fn compare(lhs: &[Expr], rhs: &[Expr]) -> bool {
    let mut pairs = Pairs {
        shared_left: false,
        shared_right: false,
        visited: HashSet::default(),
    };
    let mut pending = Pending::new(lhs, rhs);
    while let Some((lhs, rhs)) = pending.pop() {
        for (i, (a, b)) in lhs.iter().zip(rhs).enumerate() {
            #[cfg(test)]
            tests::visit();

            let (Expr::Call { head: h, args: xs }, Expr::Call { head: k, args: ys }) = (a, b)
            else {
                if atoms(a, b) != Some(true) {
                    return false;
                }
                continue;
            };
            let descend_head = pairs.needs_comparison(&h.0, &k.0)
                && match atoms(h, k) {
                    Some(true) => false,
                    Some(false) => return false,
                    None => true,
                };
            let descend_args = pairs.needs_comparison(&xs.0, &ys.0);
            if descend_args && xs.len() != ys.len() {
                return false;
            }
            if !descend_head && !descend_args {
                continue;
            }
            if i + 1 < lhs.len() {
                pending.push((&lhs[i + 1..], &rhs[i + 1..]));
            }
            if descend_args {
                pending.push((xs, ys));
            }
            if descend_head {
                pending.push((slice::from_ref(h.as_ref()), slice::from_ref(k.as_ref())));
            }
            break;
        }
    }
    #[cfg(test)]
    tests::completed(pairs.visited.len());
    true
}

type Slices<'a> = (&'a [Expr], &'a [Expr]);

// Keep a few pending branches inline. Deeper branching spills to a Vec
// without growing the native call stack.
struct Pending<'a> {
    inline: [Slices<'a>; 4],
    len: usize,
    overflow: Vec<Slices<'a>>,
}

impl<'a> Pending<'a> {
    fn new(lhs: &'a [Expr], rhs: &'a [Expr]) -> Self {
        #[cfg(test)]
        tests::worklist();
        Self {
            inline: [(lhs, rhs); 4],
            len: 1,
            overflow: Vec::new(),
        }
    }

    fn push(&mut self, pair: Slices<'a>) {
        if self.len < self.inline.len() {
            self.inline[self.len] = pair;
            self.len += 1;
        } else {
            self.overflow.push(pair);
        }
    }

    fn pop(&mut self) -> Option<Slices<'a>> {
        if let Some(pair) = self.overflow.pop() {
            return Some(pair);
        }
        self.len = self.len.checked_sub(1)?;
        Some(self.inline[self.len])
    }
}
