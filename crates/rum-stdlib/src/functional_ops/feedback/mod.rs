//! Stdlib transitions for feedback calls. The VM owns the cursor and evaluates
//! every expression returned by a transition on its own operand/call stacks.
use super::*;
use rum_core::SharedArgs;
use rum_runtime::kernel_api::{list_items, vm_feedback::*};

mod arithmetic;
mod folds;
mod iteration;
mod predicates;
pub(crate) mod prepared;

fn is_iteration(name: Symbol) -> bool {
    name.name().starts_with("Nest") || name.name().starts_with("FixedPoint")
}

type Transition = Result<Step, EvalError>;

enum Start {
    Run(Cursor),
    Done(Expr),
}

fn residual(name: Symbol, args: &SharedArgs) -> Expr {
    Expr::call_with_shared_args(Expr::Atom(Atom::Symbol(name)), args.clone())
}

fn unsupported(reason: &str) -> EvalError {
    EvalError::VmError(reason.to_owned())
}

fn call(f: &Expr, args: Vec<Expr>) -> Step {
    Step::Evaluate(Expr::call(f.clone(), args))
}

fn list(items: Vec<Expr>) -> Expr {
    Expr::call(system_expr("List"), items)
}

fn items(source: &Expr) -> Option<SharedArgs> {
    let Expr::Call { head, args } = source else {
        return None;
    };
    if is_system_symbol_name(head, "Association") {
        let entries = association_entries_from_expr(source)?;
        return Some(
            entries
                .into_iter()
                .map(|(_, value)| value)
                .collect::<Vec<_>>()
                .into(),
        );
    }
    Some(args.clone())
}

fn sequence_items(source: &Expr) -> Option<SharedArgs> {
    items(source).or_else(|| match source {
        Expr::Call { args, .. } => Some(args.clone()),
        Expr::Atom(_) => None,
    })
}

pub(crate) fn advance(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
    cursor: &mut Cursor,
    answer: Option<Expr>,
) -> Transition {
    let n = name.name();
    if matches!(cursor, Cursor::Start) {
        let start = match n {
            "Accumulate" | "Fold" | "FoldList" | "FoldPair" | "FoldWhile" | "SequenceFold"
            | "SequenceFoldList" => folds::start(s, name, args, None)?,
            "Nest" | "NestList" | "FixedPoint" | "FixedPointList" | "NestWhile"
            | "NestWhileList" => iteration::start(s, name, args)?,
            "Dot" | "Inner" | "Differences" => arithmetic::start(s, name, args)?,
            n if FAMILY.contains(&n) => predicates::start(s, name, args)?,
            _ => return batch_step(cursor, crate::vm_cursors::start(s, name, args.clone())?),
        };
        match start {
            Start::Run(state) => *cursor = state,
            Start::Done(value) => return Ok(Step::Return(value)),
        }
    }
    match cursor {
        Cursor::Fold(f) if is_iteration(name) => iteration::advance(s, n, f, answer),
        Cursor::Fold(f) => folds::advance(name, args, f, answer, None),
        Cursor::Predicate(p) => predicates::advance(s, name, args, p, answer),
        Cursor::Differences(d) => arithmetic::difference(s, d, answer),
        Cursor::Dot(d) => arithmetic::dot(s, name, args, d, answer),
        Cursor::Batch(batch) => {
            let batch = batch
                .take()
                .ok_or_else(|| unsupported("missing ordered batch"))?;
            batch_step(cursor, batch.advance(s, answer)?)
        }
        Cursor::Tail => answer
            .map(Step::Return)
            .ok_or_else(|| unsupported("missing batch tail")),
        Cursor::Start => Err(unsupported("feedback cursor was not initialized")),
    }
}

fn width(expr: Option<&Expr>) -> Option<usize> {
    match expr {
        None => Some(1),
        Some(e) if is_system_symbol_name(e, "All") => Some(usize::MAX),
        Some(e) => expr_as_positive_usize(e),
    }
}

fn recent(history: &[Expr], width: usize) -> Vec<Expr> {
    history[history.len().saturating_sub(width)..].to_vec()
}

fn batch_step(
    cursor: &mut Cursor,
    next: rum_runtime::kernel_api::vm_reconstruct::library::Next,
) -> Transition {
    use rum_runtime::kernel_api::vm_reconstruct::library::Next;
    Ok(match next {
        Next::Done(value) => Step::Return(value),
        Next::Tail(call) => {
            *cursor = Cursor::Tail;
            Step::Evaluate(call)
        }
        Next::Run(batch) => {
            *cursor = Cursor::Batch(Some(batch));
            Step::Continue
        }
        Next::Call(call, batch) => {
            *cursor = Cursor::Batch(Some(batch));
            Step::Evaluate(call)
        }
    })
}
