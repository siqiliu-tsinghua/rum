//! Prefix value encoding. Calls count their head as a child in addition
//! to their arity. Traversals count occurrences even for shared subtrees.

use super::budget::{ALLOCATION, Budget, Deadline, Phase};
use super::symbols::{Index, Key, key};
use super::wire::{MAX_INTEGER, MAX_ROWS, Reader, Writer};
use super::{Atom, BigInt, Expr, Rational, Result};
use num_integer::Integer;
use num_traits::{One, Signed, Zero};
use std::collections::BTreeSet;

const MAX_NODES: usize = 1_000_000;
const MAX_DEPTH: usize = 128;

#[derive(Default)]
pub(super) struct Nodes(usize);

impl Nodes {
    fn charge(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH || self.0 == MAX_NODES {
            return Err("expression depth or node limit");
        }
        self.0 += 1;
        Ok(())
    }

    pub(super) fn collect<'a>(
        &mut self,
        value: &'a Expr,
        keys: &mut BTreeSet<Key<'a>>,
        deadline: &Deadline,
    ) -> Result<()> {
        walk(value, |node, depth| {
            deadline.poll(Phase::Capture)?;
            self.charge(depth)?;
            if let Expr::Atom(Atom::Symbol(symbol)) = node {
                keys.insert(key(symbol));
                if keys.len() > MAX_ROWS {
                    return Err("too many symbols");
                }
            }
            Ok(())
        })
    }
}

fn walk<'a>(value: &'a Expr, mut visit: impl FnMut(&'a Expr, usize) -> Result<()>) -> Result<()> {
    let mut pending = Vec::new();
    pending.try_reserve(1).map_err(|_| ALLOCATION)?;
    pending.push((value, 1));
    while let Some((expr, depth)) = pending.pop() {
        visit(expr, depth)?;
        if let Expr::Call { head, args } = expr {
            if args.len() >= MAX_NODES - pending.len() {
                return Err("too many call arguments");
            }
            pending
                .try_reserve(args.len() + 1)
                .map_err(|_| ALLOCATION)?;
            pending.extend(args.iter().rev().map(|arg| (arg, depth + 1)));
            pending.push((head, depth + 1));
        }
    }
    Ok(())
}

pub(super) fn write(value: &Expr, index: &Index<'_>, out: &mut Writer) -> Result<()> {
    walk(value, |node, _| match node {
        Expr::Atom(Atom::Symbol(s)) => {
            out.byte(0)?;
            out.index(index.index(key(s))?)
        }
        Expr::Atom(Atom::String(text)) => {
            out.byte(1)?;
            out.text(text)
        }
        Expr::Atom(Atom::Integer(n)) => {
            out.byte(2)?;
            write_integer(out, &n.to_bigint())
        }
        Expr::Atom(Atom::Rational(r)) => {
            out.byte(3)?;
            write_integer(out, r.numerator())?;
            write_integer(out, r.denominator())?;
            check_rational(r.numerator(), r.denominator())
        }
        Expr::Call { args, .. } => {
            out.byte(4)?;
            out.index(args.len())
        }
    })
}

fn write_integer(out: &mut Writer, n: &BigInt) -> Result<()> {
    if n.bits() > (MAX_INTEGER * 8) as u64 {
        return Err("integer too large");
    }
    out.byte(u8::from(n.is_negative()))?;
    if n.is_zero() {
        out.magnitude(&[])
    } else {
        out.magnitude(&n.to_bytes_le().1)
    }
}

fn check_rational(n: &BigInt, d: &BigInt) -> Result<()> {
    if d <= &BigInt::one() || !n.gcd(d).is_one() {
        return Err("non-canonical rational");
    }
    Ok(())
}

// A row holds one flat prefix stream for lhs, rhs and every guard. Calls
// record their subtree length, so validation can skip an entire child in
// O(1). Even a truncated million-child call owns only the tokens read.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Node<'a> {
    Symbol(usize),
    String(&'a str),
    Number(&'a [u8]),
    Call { arity: usize, span: usize },
}

impl Node<'_> {
    pub(super) fn span(&self) -> usize {
        match self {
            Self::Call { span, .. } => *span,
            _ => 1,
        }
    }
}

#[derive(Default)]
pub(super) struct Decoder {
    nodes: Nodes,
    // (index of call, children still needed). Reuse across every value.
    open: Vec<(usize, usize)>,
}

impl Decoder {
    pub(super) fn read<'a>(
        &mut self,
        input: &mut Reader<'a>,
        tokens: &mut Vec<Node<'a>>,
        used: &mut [bool],
        budget: &Budget,
    ) -> Result<()> {
        loop {
            budget.poll(Phase::Value)?;
            let depth = self.open.len() + 1;
            self.nodes.charge(depth)?;
            budget.depth(depth)?;
            let start = input.rest();
            let node = match input.byte()? {
                0 => {
                    let index = input.index()?;
                    *used.get_mut(index).ok_or("invalid value symbol link")? = true;
                    Node::Symbol(index)
                }
                1 => Node::String(input.text()?),
                tag @ (2 | 3) => {
                    let (negative, n, bits) = integer(input)?;
                    if tag == 3 {
                        let (minus, d, more) = integer(input)?;
                        budget.integer(bits + more)?;
                        budget.number(bits.div_ceil(64) + more.div_ceil(64), || {
                            check_rational(&number(negative, n), &number(minus, d))
                        })?;
                    } else {
                        budget.integer(bits)?;
                    }
                    Node::Number(&start[..start.len() - input.rest().len()])
                }
                4 => {
                    let arity = input.index()?;
                    if arity >= MAX_NODES - self.nodes.0 {
                        return Err("too many call arguments");
                    }
                    budget.push(&mut self.open, (tokens.len(), arity + 1))?;
                    Node::Call { arity, span: 0 }
                }
                _ => return Err("unknown value tag"),
            };
            budget.push(tokens, node)?;
            if matches!(node, Node::Call { .. }) {
                continue;
            }
            loop {
                let Some((index, left)) = self.open.last_mut() else {
                    return Ok(());
                };
                *left -= 1;
                if *left != 0 {
                    break;
                }
                let length = tokens.len() - *index;
                let Node::Call { span, .. } = &mut tokens[*index] else {
                    return Err("invalid call span");
                };
                *span = length;
                self.open.pop();
            }
        }
    }
}

fn integer<'a>(input: &mut Reader<'a>) -> Result<(bool, &'a [u8], usize)> {
    let negative = input.boolean()?;
    let magnitude = input.magnitude()?;
    if magnitude.last() == Some(&0) || (negative && magnitude.is_empty()) {
        return Err("non-minimal integer");
    }
    let bits = magnitude.len() * 8 - magnitude.last().map_or(0, |b| b.leading_zeros() as usize);
    Ok((negative, magnitude, bits))
}

fn number(negative: bool, magnitude: &[u8]) -> BigInt {
    let sign = BigInt::from(if negative { -1 } else { 1 }).sign();
    BigInt::from_bytes_le(sign, magnitude)
}

pub(super) fn materialize_number(bytes: &[u8], budget: &Budget) -> Result<Expr> {
    let mut input = Reader::new(bytes);
    let tag = input.byte()?;
    let (negative, magnitude, _) = integer(&mut input)?;
    if tag == 2 {
        if magnitude.len() >= 8 {
            budget.charge(size_of::<BigInt>() + magnitude.len().next_multiple_of(8))?;
        }
        Ok(Expr::integer(number(negative, magnitude)))
    } else {
        let (minus, d, _) = integer(&mut input)?;
        budget.charge(
            size_of::<Rational>()
                + magnitude.len().next_multiple_of(8)
                + d.len().next_multiple_of(8),
        )?;
        budget.number(magnitude.len().div_ceil(8) + d.len().div_ceil(8), || {
            let r = Rational::new(number(negative, magnitude), number(minus, d))
                .ok_or("invalid rational")?;
            Ok(Expr::rational(r))
        })
    }
}
