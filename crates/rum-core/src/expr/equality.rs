//! Structural equality. Compare chains and flat arguments directly. Only a
//! branching comparison can need the bounded tree walk or iterative fallback.

use std::slice;
use std::sync::Arc;

use super::{Atom, Expr, IntValue, SharedArgs, SharedExpr};

mod graph;

// Keep the common symbol head and small integer leaf comparisons inline.
// All other atoms use their derived structural equality.
#[inline]
pub(super) fn heads(lhs: &SharedExpr, rhs: &SharedExpr) -> Option<bool> {
    if SharedExpr::ptr_eq(lhs, rhs) {
        return Some(true);
    }
    match (lhs.as_ref(), rhs.as_ref()) {
        (Expr::Atom(Atom::Symbol(a)), Expr::Atom(Atom::Symbol(b))) => Some(a == b),
        _ => atoms(lhs, rhs),
    }
}

fn atoms(lhs: &Expr, rhs: &Expr) -> Option<bool> {
    match (lhs, rhs) {
        (Expr::Atom(a), Expr::Atom(b)) => Some(a == b),
        (Expr::Call { .. }, Expr::Call { .. }) => None,
        _ => Some(false),
    }
}

#[inline]
fn leaf(a: &Atom, b: &Atom) -> bool {
    match (a, b) {
        (Atom::Integer(IntValue::Small(x)), Atom::Integer(IntValue::Small(y))) => x == y,
        _ => a == b,
    }
}

#[inline]
pub(super) fn args(lhs: &SharedArgs, rhs: &SharedArgs) -> bool {
    #[cfg(test)]
    tests::completed(0);
    if SharedArgs::ptr_eq(lhs, rhs) {
        return true;
    }
    if lhs.len() == 1 {
        chain(lhs, rhs)
    } else {
        flat(lhs, rhs)
    }
}

pub(super) fn nested(lhs: &Expr, rhs: &Expr) -> bool {
    #[cfg(test)]
    tests::completed(0);
    chain(slice::from_ref(lhs), slice::from_ref(rhs))
}

// A single atomic argument (or none) leaves only the head to descend into.
#[inline]
fn simple_args(lhs: &[Expr], rhs: &[Expr]) -> Option<bool> {
    match (lhs, rhs) {
        ([], []) => Some(true),
        ([Expr::Atom(a)], [Expr::Atom(b)]) => {
            #[cfg(test)]
            tests::visit();
            Some(leaf(a, b))
        }
        _ => None,
    }
}

fn chain(mut lhs: &[Expr], mut rhs: &[Expr]) -> bool {
    // With no other branch left to visit, even external owners of every
    // intermediate node cannot cause a repeat. This loop uses constant stack.
    while let ([Expr::Call { head: h, args: xs }], [Expr::Call { head: k, args: ys }]) = (lhs, rhs)
    {
        match heads(h, k) {
            Some(false) => return false,
            Some(true) => {
                if SharedArgs::ptr_eq(xs, ys) {
                    return true;
                }
                lhs = xs;
                rhs = ys;
            }
            None => {
                if !SharedArgs::ptr_eq(xs, ys) {
                    match simple_args(xs, ys) {
                        Some(true) => {}
                        Some(false) => return false,
                        None => break,
                    }
                }
                lhs = slice::from_ref(h.as_ref());
                rhs = slice::from_ref(k.as_ref());
            }
        }
        #[cfg(test)]
        tests::visit();
    }
    if let Some(equal) = simple_args(lhs, rhs) {
        return equal;
    }
    flat(lhs, rhs)
}

// The evaluator can hold other references even to ordinary small calls.
// Compare at most two atomic children directly, with no recursive descent.
#[inline]
fn short_args(lhs: &[Expr], rhs: &[Expr]) -> Option<bool> {
    if let ([Expr::Atom(a), Expr::Atom(b)], [Expr::Atom(c), Expr::Atom(d)]) = (lhs, rhs) {
        #[cfg(test)]
        tests::visit();
        if !leaf(a, c) {
            return Some(false);
        }
        #[cfg(test)]
        tests::visit();
        Some(leaf(b, d))
    } else {
        simple_args(lhs, rhs)
    }
}

#[inline]
fn short_call(
    h: &SharedExpr,
    k: &SharedExpr,
    xs: &SharedArgs,
    ys: &SharedArgs,
    next: Option<&Expr>,
) -> Option<bool> {
    if !SharedArgs::ptr_eq(xs, ys) {
        // Let the pair walk handle visible repetition (e.g. f[x, x]),
        // including when x itself is a short call.
        if let Expr::Call { .. } = h.as_ref() {
            return None;
        }
        if let Some(Expr::Call { args, .. }) = next {
            if SharedArgs::ptr_eq(xs, args) {
                return None;
            }
        }
        if !short_args(xs, ys)? {
            return Some(false);
        }
    }
    heads(h, k)
}

fn flat(lhs: &[Expr], rhs: &[Expr]) -> bool {
    if lhs.len() != rhs.len() {
        return false;
    }
    for (i, (a, b)) in lhs.iter().zip(rhs).enumerate() {
        let result = match (a, b) {
            (Expr::Atom(x), Expr::Atom(y)) => Some(x == y),
            (Expr::Call { head: h, args: xs }, Expr::Call { head: k, args: ys }) => {
                short_call(h, k, xs, ys, lhs.get(i + 1))
            }
            _ => return false,
        };
        match result {
            Some(true) => {}
            Some(false) => return false,
            None => return branching(&lhs[i..], &rhs[i..]),
        }
        #[cfg(test)]
        tests::visit();
    }
    true
}

// Limit native recursion even when both inputs are unshared.
const TREE_DEPTH: usize = 32;

fn branching(lhs: &[Expr], rhs: &[Expr]) -> bool {
    // A pair cannot recur if either side is a tree. Try the other side
    // once so a DAG versus its expansion also needs no table or worklist.
    if let Some(equal) = tree(lhs, rhs, TREE_DEPTH) {
        return equal;
    }
    if let Some(equal) = tree(rhs, lhs, TREE_DEPTH) {
        return equal;
    }
    graph::compare(lhs, rhs)
}

// Descend only through uniquely owned left edges. None stops the whole
// attempt at the first possible repeat or depth limit. Retries happen only
// at the top, so any prefix is traversed at most three times in total.
fn tree(lhs: &[Expr], rhs: &[Expr], depth: usize) -> Option<bool> {
    if lhs.len() != rhs.len() {
        return Some(false);
    }
    for (a, b) in lhs.iter().zip(rhs) {
        match (a, b) {
            (Expr::Atom(x), Expr::Atom(y)) if leaf(x, y) => {}
            (Expr::Call { head: h, args: xs }, Expr::Call { head: k, args: ys }) => {
                let descend = !SharedArgs::ptr_eq(xs, ys);
                if descend && (depth == 0 || Arc::strong_count(&xs.0) > 1) {
                    return None;
                }
                let same_head = match heads(h, k) {
                    Some(equal) => equal,
                    None if depth == 0 || Arc::strong_count(&h.0) > 1 => return None,
                    None => tree(
                        slice::from_ref(h.as_ref()),
                        slice::from_ref(k.as_ref()),
                        depth - 1,
                    )?,
                };
                if !same_head || (descend && !tree(xs, ys, depth - 1)?) {
                    return Some(false);
                }
            }
            _ => return Some(false),
        }
        #[cfg(test)]
        tests::visit();
    }
    Some(true)
}

#[cfg(test)]
mod tests;
