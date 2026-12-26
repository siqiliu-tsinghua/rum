//! Prefix value encoding. Calls count their head as a child in addition
//! to their arity. Traversals count occurrences even for shared subtrees.

use super::symbols::{Index, Key, key};
use super::wire::{MAX_INTEGER, Reader, Writer};
use super::{Atom, BigInt, Expr, Rational, Result, Symbol};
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
    ) -> Result<()> {
        walk(value, |node, depth| {
            self.charge(depth)?;
            if let Expr::Atom(Atom::Symbol(symbol)) = node {
                keys.insert(key(symbol));
            }
            Ok(())
        })
    }
}

fn walk<'a>(value: &'a Expr, mut visit: impl FnMut(&'a Expr, usize) -> Result<()>) -> Result<()> {
    let mut pending = vec![(value, 1)];
    while let Some((expr, depth)) = pending.pop() {
        visit(expr, depth)?;
        if let Expr::Call { head, args } = expr {
            if args.len() >= MAX_NODES - pending.len() {
                return Err("too many call arguments");
            }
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

fn read_integer(input: &mut Reader<'_>) -> Result<BigInt> {
    let negative = input.boolean()?;
    let magnitude = input.magnitude()?;
    if magnitude.last() == Some(&0) || (negative && magnitude.is_empty()) {
        return Err("non-minimal integer");
    }
    let sign = BigInt::from(if negative { -1 } else { 1 }).sign();
    Ok(BigInt::from_bytes_le(sign, magnitude))
}

fn check_rational(n: &BigInt, d: &BigInt) -> Result<()> {
    if d <= &BigInt::one() || !n.gcd(d).is_one() {
        return Err("non-canonical rational");
    }
    Ok(())
}

// Keep strings borrowed and symbol indices unresolved until the whole
// image has passed wire and link validation. Flat storage avoids recursive
// cleanup on truncated inputs, including incomplete compound heads.
enum Node<'a> {
    Symbol(usize),
    String(&'a str),
    Integer(BigInt),
    Rational(Rational),
    Call(usize),
}

pub(super) struct Value<'a>(Vec<Node<'a>>);

impl<'a> Value<'a> {
    // Reject links to an unrelated owner before interning any text.
    // Exact tag position and dispatch checks follow on the rebuilt tree.
    pub(super) fn possible_rule_for(&self, owner: usize) -> bool {
        matches!(self.0.first(), Some(Node::Call(_)))
            && self
                .0
                .iter()
                .any(|node| matches!(node, Node::Symbol(i) if *i == owner))
    }

    pub(super) fn read(
        input: &mut Reader<'a>,
        nodes: &mut Nodes,
        used: &mut [bool],
    ) -> Result<Self> {
        let mut remaining = vec![1usize];
        let mut tokens = Vec::new();
        while let Some(left) = remaining.last_mut() {
            if *left == 0 {
                remaining.pop();
                continue;
            }
            *left -= 1;
            nodes.charge(remaining.len())?;
            let node = match input.byte()? {
                0 => {
                    let index = input.index()?;
                    *used.get_mut(index).ok_or("invalid value symbol link")? = true;
                    Node::Symbol(index)
                }
                1 => Node::String(input.text()?),
                2 => Node::Integer(read_integer(input)?),
                3 => {
                    let n = read_integer(input)?;
                    let d = read_integer(input)?;
                    check_rational(&n, &d)?;
                    Node::Rational(Rational::new(n, d).ok_or("invalid rational")?)
                }
                4 => {
                    let arity = input.index()?;
                    if arity >= MAX_NODES - nodes.0 {
                        return Err("too many call arguments");
                    }
                    remaining.push(arity + 1);
                    Node::Call(arity)
                }
                _ => return Err("unknown value tag"),
            };
            tokens.push(node);
        }
        Ok(Self(tokens))
    }

    pub(super) fn into_expr(self, symbols: &[Symbol]) -> Result<Expr> {
        let mut stack = Vec::new();
        for token in self.0.into_iter().rev() {
            let expr = match token {
                Node::Symbol(i) => {
                    Expr::Atom(Atom::Symbol(*symbols.get(i).ok_or("invalid symbol link")?))
                }
                Node::String(text) => Expr::string(text),
                Node::Integer(n) => Expr::integer(n),
                Node::Rational(r) => Expr::rational(r),
                Node::Call(arity) => {
                    let head = stack.pop().ok_or("missing call head")?;
                    let start = stack.len().checked_sub(arity).ok_or("missing arguments")?;
                    let mut args = stack.split_off(start);
                    args.reverse();
                    Expr::call(head, args)
                }
            };
            stack.push(expr);
        }
        if stack.len() != 1 {
            return Err("invalid expression size");
        }
        stack.pop().ok_or("missing expression")
    }
}
