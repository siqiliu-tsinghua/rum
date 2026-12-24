//! A postorder cut of the prepared operand. The borrowed source keeps all
//! allocation keys live. Only the ordinary evaluator can run or park guests.
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;

pub(in crate::runtime) fn release_wrapper(n: &Symbol) -> bool {
    n.is_system()
        && n.identity().is_none()
        && matches!(
            n.name(),
            "Hold"
                | "HoldForm"
                | "HoldComplete"
                | "HoldPattern"
                | "HoldFirst"
                | "HoldRest"
                | "HoldAll"
                | "HoldAllComplete"
        )
}

fn opaque(head: &Expr) -> bool {
    expr_as_symbol(head).is_some_and(|n| n.is_system_name("LazyList") && n.identity().is_none())
}

enum Work<'a> {
    Visit(&'a Expr),
    Head(&'a SharedExpr),
    Args(&'a SharedArgs, usize),
}

// Heads and argument vectors can be shared independently. Their allocations
// are distinct and nonempty even for the empty Vec. Remember unchanged
// allocations too, so a shared miss is as cheap as a shared hit.
enum Piece {
    Same,
    Head(SharedExpr),
    Args(SharedArgs),
}

#[derive(Default)]
struct Finished {
    index: HashMap<usize, usize>,
    pieces: Vec<Piece>,
    sequence: Option<SharedExpr>,
}

impl Drop for Finished {
    fn drop(&mut self) {
        // On a limit or cancellation error a partially built deep chain
        // may have no other owner. Release parents before their children.
        while self.pieces.pop().is_some() {}
    }
}

impl Finished {
    fn remember(
        &mut self,
        budget: &mut Budget<'_>,
        key: usize,
        piece: Piece,
    ) -> Result<(), EvalError> {
        budget.entry(&mut self.index)?;
        self.index.insert(key, self.pieces.len());
        budget.push(&mut self.pieces, piece)
    }

    fn get(&self, key: usize) -> Option<&Piece> {
        self.index.get(&key).map(|i| &self.pieces[*i])
    }

    fn replacement(
        &mut self,
        budget: &mut Budget<'_>,
        value: &Expr,
    ) -> Result<Option<Expr>, EvalError> {
        let Expr::Call { head, args } = value else {
            return Ok(None);
        };
        if expr_as_symbol(head).is_some_and(release_wrapper) {
            // A cut is terminal, including when its payload is another hold.
            return Ok(Some(if let [only] = args.as_slice() {
                budget.copy(only)?
            } else {
                if self.sequence.is_none() {
                    budget.head()?;
                }
                let sequence = self
                    .sequence
                    .get_or_insert_with(|| SharedExpr::new(system_expr("Sequence")));
                Expr::call_shared(sequence.clone(), args.clone())
            }));
        }
        if opaque(head) {
            return Ok(None);
        }
        let new_head = self.get(head.ptr_key());
        let new_args = self.get(args.ptr_key());
        Ok(match (new_head, new_args) {
            (Some(Piece::Head(h)), Some(Piece::Args(a))) => {
                Some(Expr::call_shared(h.clone(), a.clone()))
            }
            (Some(Piece::Head(h)), _) => Some(Expr::call_shared(h.clone(), args.clone())),
            (_, Some(Piece::Args(a))) => Some(Expr::call_shared(head.clone(), a.clone())),
            _ => None,
        })
    }

    fn arguments(
        &mut self,
        budget: &mut Budget<'_>,
        args: &SharedArgs,
    ) -> Result<Piece, EvalError> {
        // Don't allocate for a miss. On the first hit copy the unchanged
        // prefix just once, then append directly to the final allocation.
        let mut output = Vec::new();
        for (i, item) in args.iter().enumerate() {
            budget.poll()?;
            if let Some(changed) = self.replacement(budget, item)? {
                if output.is_empty() {
                    output = budget.arguments(args.len())?;
                    for prior in &args[..i] {
                        budget.poll()?;
                        output.push(budget.copy(prior)?);
                    }
                }
                output.push(changed);
            } else if !output.is_empty() {
                output.push(budget.copy(item)?);
            }
        }
        Ok(if output.is_empty() {
            Piece::Same
        } else {
            Piece::Args(output.into())
        })
    }
}

impl Session {
    pub(in crate::runtime) fn release_hold_once(
        &self,
        value: &Expr,
    ) -> Result<Option<Expr>, EvalError> {
        let mut budget = Budget::new(self);
        let mut done = Finished::default();
        let mut stack = Vec::new();
        let mut next = Some(Work::Visit(value));
        while let Some(task) = next {
            budget.poll()?;
            match task {
                Work::Visit(Expr::Call { head, args })
                    if !expr_as_symbol(head).is_some_and(release_wrapper) && !opaque(head) =>
                {
                    budget.push(&mut stack, Work::Args(args, 0))?;
                    if matches!(head.as_ref(), Expr::Call { .. })
                        && !done.index.contains_key(&head.ptr_key())
                    {
                        budget.push(&mut stack, Work::Head(head))?;
                        budget.push(&mut stack, Work::Visit(head))?;
                    }
                }
                Work::Visit(_) => (),
                Work::Head(head) => {
                    let result = if let Some(changed) = done.replacement(&mut budget, head)? {
                        budget.head()?;
                        Piece::Head(SharedExpr::new(changed))
                    } else {
                        Piece::Same
                    };
                    done.remember(&mut budget, head.ptr_key(), result)?;
                }
                Work::Args(args, 0) if done.index.contains_key(&args.ptr_key()) => (),
                Work::Args(args, i) => {
                    if let Some(item) = args.get(i) {
                        budget.push(&mut stack, Work::Args(args, i + 1))?;
                        next = Some(Work::Visit(item));
                        continue;
                    }
                    let result = done.arguments(&mut budget, args)?;
                    done.remember(&mut budget, args.ptr_key(), result)?;
                }
            }
            next = stack.pop();
        }
        // An unchanged root is returned by cloning the prepared operand.
        // Only a bare atom can own additional bytes in that shallow copy.
        if let Expr::Atom(atom) = value {
            budget.atom(atom)?;
        }
        done.replacement(&mut budget, value)
    }
}
