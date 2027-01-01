//! Lend untraced native-loop state across one synchronous guest call.
//!
//! A host alias (`Session::register_builtin` under a name the cursor table does
//! not dispatch) runs these native loops. The loop's accumulator is a Rust
//! local, so a gensym sweep inside `Session::evaluate` cannot see a callback
//! product that lives only there. `with_lent_frame_roots` publishes that state
//! for the call and releases it before the local is used again, including when
//! the call suspends. A still-shared lend is an error: cloning the accumulator
//! would hide the broken release.
//!
//! Guest names that `install_core` installs a cursor for never enter these
//! loops. An empty accumulator skips the publication, so a boolean `And` /
//! `Or` / `Nand` / `Nor` that has not kept a non-boolean pays nothing.

use std::mem;
use std::sync::Arc;

use rum_core::Expr;
use rum_runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use rum_runtime::{EvalError, Session};

#[derive(FrameRootTrace)]
struct LoopHold<T> {
    value: T,
}

fn still_lent() -> EvalError {
    EvalError::VmError("native loop state is still lent".to_owned())
}

struct SlotRestore<'a, T> {
    slot: &'a mut T,
    held: Option<Arc<LoopHold<T>>>,
}

impl<T> Drop for SlotRestore<'_, T> {
    fn drop(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if let Ok(holder) = Arc::try_unwrap(held) {
            *self.slot = holder.value;
        }
    }
}

impl<T> SlotRestore<'_, T> {
    fn restore(mut self) -> Result<(), EvalError> {
        let held = self.held.take().expect("loop hold is armed");
        match Arc::try_unwrap(held) {
            Ok(holder) => {
                *self.slot = holder.value;
                Ok(())
            }
            Err(held) => {
                self.held = Some(held);
                Err(still_lent())
            }
        }
    }
}

struct PairRestore<'a, A, B> {
    first: &'a mut A,
    second: &'a mut B,
    held: Option<Arc<LoopHold<(A, B)>>>,
}

impl<A, B> Drop for PairRestore<'_, A, B> {
    fn drop(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if let Ok(holder) = Arc::try_unwrap(held) {
            *self.first = holder.value.0;
            *self.second = holder.value.1;
        }
    }
}

impl<A, B> PairRestore<'_, A, B> {
    fn restore(mut self) -> Result<(), EvalError> {
        let held = self.held.take().expect("loop hold is armed");
        match Arc::try_unwrap(held) {
            Ok(holder) => {
                *self.first = holder.value.0;
                *self.second = holder.value.1;
                Ok(())
            }
            Err(held) => {
                self.held = Some(held);
                Err(still_lent())
            }
        }
    }
}

pub(crate) fn slot_during<T, R>(
    session: &mut Session,
    slot: &mut T,
    vacant: impl FnOnce(&T) -> bool,
    empty: impl FnOnce() -> T,
    run: impl FnOnce(&mut Session) -> R,
) -> Result<R, EvalError>
where
    T: FrameRootTrace + Send + Sync + 'static,
{
    if vacant(slot) {
        return Ok(run(session));
    }
    let held = Arc::new(LoopHold {
        value: mem::replace(slot, empty()),
    });
    let guard = SlotRestore {
        slot,
        held: Some(held),
    };
    let produced = {
        let roots = guard.held.as_ref().expect("loop hold is armed");
        session.with_lent_frame_roots(roots, run)
    };
    guard.restore()?;
    Ok(produced)
}

pub(crate) fn slot_eval<T>(
    session: &mut Session,
    slot: &mut T,
    vacant: impl FnOnce(&T) -> bool,
    empty: impl FnOnce() -> T,
    expr: Expr,
) -> Result<Expr, EvalError>
where
    T: FrameRootTrace + Send + Sync + 'static,
{
    slot_during(session, slot, vacant, empty, |session| {
        session.evaluate(expr)
    })?
}

pub(crate) fn vec_eval<T>(
    session: &mut Session,
    slot: &mut Vec<T>,
    expr: Expr,
) -> Result<Expr, EvalError>
where
    T: FrameRootTrace + Send + Sync + 'static,
{
    slot_eval(session, slot, Vec::is_empty, Vec::new, expr)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pair_during<A, B, R>(
    session: &mut Session,
    first: &mut A,
    second: &mut B,
    vacant: impl FnOnce(&A, &B) -> bool,
    empty_first: impl FnOnce() -> A,
    empty_second: impl FnOnce() -> B,
    run: impl FnOnce(&mut Session) -> R,
) -> Result<R, EvalError>
where
    A: FrameRootTrace + Send + Sync + 'static,
    B: FrameRootTrace + Send + Sync + 'static,
{
    if vacant(first, second) {
        return Ok(run(session));
    }
    let held = Arc::new(LoopHold {
        value: (
            mem::replace(first, empty_first()),
            mem::replace(second, empty_second()),
        ),
    });
    let guard = PairRestore {
        first,
        second,
        held: Some(held),
    };
    let produced = {
        let roots = guard.held.as_ref().expect("loop hold is armed");
        session.with_lent_frame_roots(roots, run)
    };
    guard.restore()?;
    Ok(produced)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pair_eval<A, B>(
    session: &mut Session,
    first: &mut A,
    second: &mut B,
    vacant: impl FnOnce(&A, &B) -> bool,
    empty_first: impl FnOnce() -> A,
    empty_second: impl FnOnce() -> B,
    expr: Expr,
) -> Result<Expr, EvalError>
where
    A: FrameRootTrace + Send + Sync + 'static,
    B: FrameRootTrace + Send + Sync + 'static,
{
    pair_during(
        session,
        first,
        second,
        vacant,
        empty_first,
        empty_second,
        |session| session.evaluate(expr),
    )?
}

/// Lend an existing shared allocation. The count must return to its pre-call
/// value; a leftover lend is the same error as a slot that will not unwrap.
pub(crate) fn shared_eval<T>(
    session: &mut Session,
    roots: &Arc<T>,
    expr: Expr,
) -> Result<Expr, EvalError>
where
    T: FrameRootTrace + Send + Sync + 'static,
{
    let before = Arc::strong_count(roots);
    let produced = session.with_lent_frame_roots(roots, |session| session.evaluate(expr));
    if Arc::strong_count(roots) != before {
        return Err(still_lent());
    }
    produced
}
