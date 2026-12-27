//! Only complete, validated calls reach this pass. Allocate the final
//! argument buffer once and fold children into it in wire order.

use super::budget::{Budget, MEMORY, Phase};
use super::values::{Node, materialize_number};
use super::{Atom, Expr, Result, Symbol};

struct Frame {
    head: Option<Expr>,
    arity: usize,
    args: Vec<Expr>,
}

#[derive(Default)]
pub(super) struct Builder {
    stack: Vec<Frame>,
    held: usize,
}

impl Builder {
    #[inline]
    pub(super) fn take_charge(&mut self) -> usize {
        std::mem::take(&mut self.held)
    }

    pub(super) fn value<'a, const VERSION: u16>(
        &mut self,
        tokens: &mut impl Iterator<Item = Node<'a>>,
        symbols: &[Symbol],
        budget: &Budget<VERSION>,
    ) -> Result<Expr> {
        for token in tokens {
            budget.poll(Phase::Materialize)?;
            // Match the session occurrence proxy in the already polled
            // walk. Each occurrence pays for its inline Expr, even a head.
            self.held = self.held.checked_add(size_of::<Expr>()).ok_or(MEMORY)?;
            let (mut value, extra) = match token {
                Node::Symbol(i) => {
                    let symbol = *symbols.get(i).ok_or("invalid symbol link")?;
                    let bytes = symbol.context().len() + symbol.name().len();
                    (Expr::Atom(Atom::Symbol(symbol)), bytes)
                }
                Node::String(text) => {
                    let owned = budget.text(text)?;
                    let bytes = owned.capacity();
                    (Expr::string(owned), bytes)
                }
                Node::Number(bytes) => materialize_number(bytes, budget)?,
                Node::Call { arity, .. } => {
                    // SharedExpr and SharedArgs each include two Arc counters.
                    budget.charge(
                        size_of::<Expr>() + size_of::<Vec<Expr>>() + 4 * size_of::<usize>(),
                    )?;
                    let frame = Frame {
                        head: None,
                        arity,
                        args: budget.vec(arity)?,
                    };
                    budget.push(&mut self.stack, frame)?;
                    continue;
                }
            };
            self.held = self.held.checked_add(extra).ok_or(MEMORY)?;
            loop {
                let Some(frame) = self.stack.last_mut() else {
                    return Ok(value);
                };
                if frame.head.is_none() {
                    frame.head = Some(value);
                } else {
                    frame.args.push(value);
                }
                if frame.args.len() != frame.arity {
                    break;
                }
                budget.poll(Phase::Materialize)?;
                let frame = self.stack.pop().ok_or("missing call")?;
                let spare = frame.args.capacity() - frame.args.len();
                self.held = self
                    .held
                    .checked_add(spare.checked_mul(size_of::<Expr>()).ok_or(MEMORY)?)
                    .ok_or(MEMORY)?;
                value = Expr::call(frame.head.ok_or("missing call head")?, frame.args);
                budget.cleanup.keep(&value, self.stack.len() + 1, budget)?;
            }
        }
        Err("missing expression")
    }
}
