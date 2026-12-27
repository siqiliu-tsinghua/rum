//! Stable, interruptible merge sort on indices. Keep the only copy of
//! each Expr in its original vector until the permutation is complete.

use super::order::{compare, negative};
use super::{Budget, Expr, Phase, Result};
use crate::runtime::power_args;

pub(super) fn sort<const VERSION: u16>(args: &mut [Expr], budget: &Budget<VERSION>) -> Result<()> {
    let n = args.len();
    // In rum's canonical order a negative power compares by base, but
    // two ordinary terms can compare by rank. Mixed powers can therefore
    // form cycles. Preserve the evaluator's comparisons on short lists
    // (the workspace toolchain uses insertion up to 20) and whole runs.
    if n <= 20 {
        for i in 1..n {
            let mut j = i;
            while j > 0 && compare(&args[j], &args[j - 1], budget)?.is_lt() {
                args.swap(j - 1, j);
                j -= 1;
            }
        }
        return Ok(());
    }
    if whole_run(args, budget)? {
        return Ok(());
    }
    let mut order = budget.vec(n)?;
    let mut scratch = budget.vec(n)?;
    for i in 0..n {
        budget.poll(Phase::Normalize)?;
        order.push(i);
    }
    let mut width = 1;
    while width < n {
        scratch.clear();
        for run in order.chunks(width * 2) {
            let (mut left, mut right) = run.split_at(width.min(run.len()));
            while let (Some((&a, rest_a)), Some((&b, rest_b))) =
                (left.split_first(), right.split_first())
            {
                budget.poll(Phase::Normalize)?;
                if compare(&args[a], &args[b], budget)?.is_gt() {
                    scratch.push(b);
                    right = rest_b;
                } else {
                    scratch.push(a);
                    left = rest_a;
                }
            }
            scratch.extend_from_slice(left);
            scratch.extend_from_slice(right);
        }
        std::mem::swap(&mut scratch, &mut order);
        width *= 2;
    }
    for (destination, &source) in order.iter().enumerate() {
        budget.poll(Phase::Normalize)?;
        scratch[source] = destination;
    }
    for i in 0..n {
        budget.poll(Phase::Normalize)?;
        while scratch[i] != i {
            budget.poll(Phase::Normalize)?;
            let next = scratch[i];
            args.swap(i, next);
            scratch.swap(i, next);
        }
    }
    verify(args, budget)
}

fn whole_run<const VERSION: u16>(args: &mut [Expr], budget: &Budget<VERSION>) -> Result<bool> {
    let descending = compare(&args[1], &args[0], budget)?.is_lt();
    for pair in args[1..].windows(2) {
        if compare(&pair[1], &pair[0], budget)?.is_lt() != descending {
            return Ok(false);
        }
    }
    if descending {
        for i in 0..args.len() / 2 {
            budget.poll(Phase::Normalize)?;
            args.swap(i, args.len() - 1 - i);
        }
    }
    Ok(true)
}

// The ordinary subset has a total structural order. Check its neighbors
// and every pair involving a negative power, including nested powers.
// Reject a cycle instead of publishing an arbitrary merge permutation.
// The common case is linear. Each exceptional pair polls the clock.
fn verify<const VERSION: u16>(args: &[Expr], budget: &Budget<VERSION>) -> Result<()> {
    const INVALID: &str = "inconsistent canonical order";
    let mut prior = None;
    for (i, arg) in args.iter().enumerate() {
        if has_negative_power(arg, budget)? {
            for (j, other) in args.iter().enumerate() {
                let order = compare(arg, other, budget)?;
                if (j < i && order.is_lt()) || (i < j && order.is_gt()) {
                    return Err(INVALID);
                }
            }
        } else {
            if let Some(prev) = prior {
                if compare(prev, arg, budget)?.is_gt() {
                    return Err(INVALID);
                }
            }
            prior = Some(arg);
        }
    }
    Ok(())
}

fn has_negative_power<const VERSION: u16>(
    mut expr: &Expr,
    budget: &Budget<VERSION>,
) -> Result<bool> {
    let mut stack = budget.stack();
    loop {
        budget.poll(Phase::Compare)?;
        if let Expr::Call { head, args } = expr {
            if negative(power_args(expr)).is_some() {
                return Ok(true);
            }
            if !args.is_empty() {
                stack.push(args.as_slice())?;
            }
            expr = head;
        } else if let Some((first, rest)) = stack.pop().and_then(|xs| xs.split_first()) {
            if !rest.is_empty() {
                stack.push(rest)?;
            }
            expr = first;
        } else {
            return Ok(false);
        }
    }
}
