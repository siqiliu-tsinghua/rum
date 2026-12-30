//! Prepared ABI for saved catalog pointers. The binding selects an operation
//! independently of the supplied head and the session's current registration.
//! Only the callback returned by the shared VM cursor is evaluated.
use super::*;
use rum_runtime::kernel_api::{
    AbandonmentContext, ContinueToken, FrameAbandon, FrameAbandonAction, TypedAction, TypedFrame,
};
use std::sync::{Arc, Mutex};

struct Prepared {
    name: Symbol,
    fallback: Option<Expr>,
    args: SharedArgs,
    fold: Fold,
}

impl FrameRootTrace for Prepared {
    fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        self.name.trace_roots(visitor);
        self.fallback.trace_roots(visitor);
        self.args.trace_roots(visitor);
        self.fold.trace_roots(visitor);
        // The slot charge already covers the cursor. Count its vector
        // backing and the two argument allocations as on Frame::Feedback.
        for args in [&self.args, &self.fold.items] {
            visitor.visit_vm_capacity(1, 2 * size_of::<usize>() + size_of::<Vec<Expr>>());
            visitor.visit_vm_capacity(args.capacity() - args.len(), size_of::<Expr>());
        }
        visitor.visit_vm_capacity(self.fold.history.capacity(), size_of::<Expr>());
    }
}

impl Prepared {
    fn next(&mut self, s: &Session, answer: Option<Expr>) -> Transition {
        if is_iteration(self.name) {
            iteration::advance(s, self.name.name(), &mut self.fold, answer)
        } else {
            // The public FoldPair handler accepts any binary application as
            // the pair. Its projector receives a List. A projector result
            // is already the output and must retain its original head.
            let answer = match answer {
                Some(Expr::Call { head, args })
                    if self.name.name() == "FoldPair"
                        && matches!(self.fold.phase, Phase::Step)
                        && args.len() == 2
                        && !is_system_symbol_name(&head, "List") =>
                {
                    Some(Expr::call_with_shared_args(system_expr("List"), args))
                }
                value => value,
            };
            folds::advance(
                self.name,
                &self.args,
                &mut self.fold,
                answer,
                self.fallback.as_ref(),
            )
        }
    }

    fn drive(self, s: &mut Session) -> Result<Expr, EvalError> {
        // The live cursor is a Rust local across each synchronous guest call.
        // Lend its roots to the session for that call so a sweep at a Module
        // finish inside the callback still sees the history, current value,
        // operands and fallback this local owns.
        let mut cursor = Arc::new(self);
        let mut answer = None;
        loop {
            // The previous iteration's lent slot is released, so the cursor
            // is unique here; a clone-on-advance would hide a broken lend
            // behind an unbounded cost instead of surfacing it.
            let step = match Arc::get_mut(&mut cursor) {
                Some(live) => live.next(s, answer.take())?,
                None => return Err(unsupported("feedback cursor is still lent")),
            };
            match step {
                Step::Continue => (),
                Step::Return(value) => return Ok(value),
                Step::Evaluate(expr) => {
                    let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));
                    let witness = rum_runtime::kernel_api::slot_witness(&produced);
                    match produced {
                        Ok(value) => answer = Some(value),
                        Err(EvalError::InputRequired { request }) => {
                            return witness.suspend(s, request, FeedbackAnswer::new(cursor));
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
        }
    }
}

// Allocate only at a real wait. Transfer the history once at wake instead
// of cloning a growing vector. The VM installs the next root before calling
// the guest, and no lock is held across evaluation or a resource check.
#[derive(FrameRootTrace, rum_runtime::kernel_api::PureFrameAbandon)]
struct FeedbackAnswer {
    state: Mutex<Option<Arc<Prepared>>>,
}

impl FeedbackAnswer {
    fn new(state: Arc<Prepared>) -> Self {
        Self {
            state: Mutex::new(Some(state)),
        }
    }
}

impl TypedFrame for FeedbackAnswer {
    type Input = Expr;
    type Output = Expr;

    fn resume<'r>(
        self: Arc<Self>,
        s: &mut Session,
        result: Result<Expr, EvalError>,
        _: ContinueToken<'r, Self>,
    ) -> TypedAction<Expr> {
        let answer = match result {
            Ok(value) => value,
            Err(error) => return TypedAction::complete(Err(error)),
        };
        let Some(mut state) = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        else {
            return TypedAction::complete(Err(unsupported("feedback answer already consumed")));
        };
        let mut answer = Some(answer);
        loop {
            let step = match Arc::get_mut(&mut state) {
                Some(live) => live.next(s, answer.take()),
                None => {
                    return TypedAction::complete(Err(unsupported(
                        "feedback answer state is still lent",
                    )));
                }
            };
            match step {
                Ok(Step::Continue) => (),
                Ok(Step::Return(value)) => return TypedAction::complete(Ok(value)),
                Ok(Step::Evaluate(expr)) => return TypedAction::evaluate(expr, Self::new(state)),
                Err(error) => return TypedAction::complete(Err(error)),
            }
        }
    }
}

fn invoke(
    s: &mut Session,
    operation: &str,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    let name = Symbol::system(operation);
    let fallback = matches!(
        operation,
        "FoldPair" | "FoldWhile" | "SequenceFold" | "SequenceFoldList"
    )
    .then_some(head);
    let initial = if is_iteration(name) {
        iteration::start(s, name, args)?
    } else {
        folds::start(s, name, args, fallback)?
    };
    match initial {
        Start::Done(value) => Ok(value),
        Start::Run(Cursor::Fold(fold)) => Prepared {
            name,
            args: args.clone(),
            fallback: fallback.cloned(),
            fold,
        }
        .drive(s),
        Start::Run(_) => Err(unsupported("expected a fold or iteration cursor")),
    }
}

pub(crate) fn fold(s: &mut Session, head: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    invoke(s, "Fold", head, args)
}

pub(crate) fn fold_list(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "FoldList", head, args)
}

pub(crate) fn fold_pair(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "FoldPair", head, args)
}

pub(crate) fn fold_while(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "FoldWhile", head, args)
}

pub(crate) fn sequence_fold(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "SequenceFold", head, args)
}

pub(crate) fn sequence_fold_list(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "SequenceFoldList", head, args)
}

pub(crate) fn nest(s: &mut Session, head: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    invoke(s, "Nest", head, args)
}

pub(crate) fn nest_list(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "NestList", head, args)
}

pub(crate) fn nest_while(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "NestWhile", head, args)
}

pub(crate) fn nest_while_list(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "NestWhileList", head, args)
}

pub(crate) fn fixed_point(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "FixedPoint", head, args)
}

pub(crate) fn fixed_point_list(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    invoke(s, "FixedPointList", head, args)
}

#[cfg(test)]
mod tests;
