//! A rule target can be inspected before encoding and again before
//! interning. Both views borrow the original storage. The wire view only
//! compares indices, and the live view never constructs synthetic names.

use super::{Index, Node, Tree};
use crate::runtime::{Expr, Symbol, expr_as_symbol};

pub(super) trait Term<'a>: Copy {
    type Item: 'a;
    type Key: Copy + Eq;
    type Symbols;

    fn slice(self) -> &'a [Self::Item];
    fn pop(forest: &mut &'a [Self::Item]) -> Option<Self>;
    fn call(self) -> Option<(Self, &'a [Self::Item], usize)>;
    fn symbol(self) -> Option<Self::Key>;
    fn system(self, symbols: &Self::Symbols) -> Option<&'a str>;

    // In a prefix tree the head and arguments are contiguous. A live
    // call keeps its head separately, so visit it before the argument slice.
    fn children(self, head: Self, args: &'a [Self::Item]) -> (&'a [Self::Item], &'a [Self::Item]);
}

impl<'a> Term<'a> for Tree<'a, 'a> {
    type Item = Node<'a>;
    type Key = usize;
    type Symbols = Index<'a>;

    #[inline]
    fn slice(self) -> &'a [Self::Item] {
        self.0
    }

    #[inline]
    fn pop(forest: &mut &'a [Self::Item]) -> Option<Self> {
        Tree::pop(forest)
    }

    #[inline]
    fn call(self) -> Option<(Self, &'a [Self::Item], usize)> {
        self.call()
    }

    #[inline]
    fn symbol(self) -> Option<usize> {
        self.symbol()
    }

    #[inline]
    fn system(self, index: &Index<'a>) -> Option<&'a str> {
        self.system(index)
    }

    #[inline]
    fn children(self, _: Self, _: &'a [Self::Item]) -> (&'a [Self::Item], &'a [Self::Item]) {
        (&self.0[1..], &[])
    }
}

impl<'a> Term<'a> for &'a Expr {
    type Item = Expr;
    type Key = Symbol;
    type Symbols = ();

    #[inline]
    fn slice(self) -> &'a [Expr] {
        std::slice::from_ref(self)
    }

    #[inline]
    fn pop(forest: &mut &'a [Expr]) -> Option<Self> {
        let (expr, rest) = forest.split_first()?;
        *forest = rest;
        Some(expr)
    }

    #[inline]
    fn call(self) -> Option<(Self, &'a [Expr], usize)> {
        let Expr::Call { head, args } = self else {
            return None;
        };
        Some((head, args, args.len()))
    }

    #[inline]
    fn symbol(self) -> Option<Symbol> {
        expr_as_symbol(self).copied()
    }

    #[inline]
    fn system(self, _: &()) -> Option<&'a str> {
        expr_as_symbol(self)
            .filter(|s| s.is_system())
            .map(Symbol::name)
    }

    #[inline]
    fn children(self, head: Self, args: &'a [Expr]) -> (&'a [Expr], &'a [Expr]) {
        (head.slice(), args)
    }
}
