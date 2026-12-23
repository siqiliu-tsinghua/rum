//! Keep the prepared call intact for upvalue/definition matching. Only a
//! miss reaches the cut, where an existing occurrence loses at most one
//! path component. Equal siblings can have different proof histories.
use super::*;
use crate::runtime::vm::feedback::Step;
use crate::runtime::{
    CallArgumentMode, EvalError, expr_as_symbol, release_wrapper, unevaluated_wrapper_arg,
};
use rum_core::{SharedArgs, SharedExpr};

#[inline(never)]
pub(super) fn stage(
    records: &mut Vec<Mark>,
    destination: Place,
    from: usize,
    args: &[Expr],
    slots: &[(CallArgumentMode, bool)],
    sequence_hold: bool,
) {
    // Mirror the ordinary Build slots, including a direct Unevaluated
    // escape whose raw payload can itself be a splicing Sequence.
    let shape = |index: usize| {
        let (mode, splice) = slots[index];
        let stripped = mode == CallArgumentMode::StrippedUnevaluated;
        let mut value = &args[index];
        if stripped {
            if let Some(inner) = unevaluated_wrapper_arg(value) {
                value = inner;
            }
        }
        let width = match value {
            Expr::Call { head, args }
                if splice
                    && !sequence_hold
                    && expr_as_symbol(head).is_some_and(|n| {
                        n.is_system_name("Sequence") && n.identity().is_none()
                    }) =>
            {
                Some(args.len())
            }
            _ => None,
        };
        (stripped, width)
    };
    // Marks can arrive in either direction. Move the prepared offset
    // between source slots instead of rescanning every earlier slot.
    let (mut prefix, mut next) = (0, 0);
    records.retain_mut(|m| {
        let Place::Operand(slot) = m.place else {
            return true;
        };
        let Some(index) = slot.checked_sub(from) else {
            return true;
        };
        if index >= args.len() || index >= slots.len() {
            return false;
        }
        let (stripped, width) = shape(index);
        if stripped && m.path.pop() != Some(0) {
            return false;
        }
        // On a long backward jump it is cheaper to start at slot zero.
        if index < next / 2 {
            (prefix, next) = (0, 0);
        }
        while next > index {
            next -= 1;
            prefix -= shape(next).1.unwrap_or(1);
        }
        while next < index {
            prefix += shape(next).1.unwrap_or(1);
            next += 1;
        }
        let mut at = prefix;
        if let Some(n) = width {
            let Some(offset) = m.path.pop().filter(|i| *i < n) else {
                return false;
            };
            at += offset;
        }
        m.path.push(at);
        m.place = destination;
        true
    });
}

fn project(path: &mut Vec<usize>, mut before: &Expr, mut after: &Expr) -> bool {
    let mut n = path.len();
    loop {
        let Expr::Call { head, args } = before else {
            return true;
        };
        if expr_as_symbol(head).is_some_and(release_wrapper) {
            let Some(i) = n.checked_sub(1) else {
                return false;
            };
            if path[i] >= args.len() {
                return false;
            }
            if args.len() == 1 {
                path.remove(i);
            }
            // Sequence retains its children's indices. Never look through
            // the payload, even when a second nested wrapper is visible.
            return true;
        }
        let Expr::Call { head: h, args: a } = after else {
            return false;
        };
        if SharedExpr::ptr_eq(head, h) && SharedArgs::ptr_eq(args, a) {
            return true;
        }
        let Some(i) = n.checked_sub(1) else {
            // A cut inside the failed selector changed its inputs.
            return false;
        };
        n = i;
        if path[i] == HEAD {
            before = head;
            after = h;
        } else if let (Some(x), Some(y)) = (args.get(path[i]), a.get(path[i])) {
            before = x;
            after = y;
        } else {
            return false;
        }
    }
}

// Only the ReleaseHold arms need the scratch result or the projection.
// Keep those locals out of the two ordinary Build frames.
#[inline(never)]
pub(in crate::runtime::vm) fn complete(
    machine: &mut Machine,
    s: &mut Session,
    args: SharedArgs,
) -> Result<(), EvalError> {
    let (depth, slot) = (machine.frames.len() + 1, machine.values.len());
    match prepare(&mut machine.state, s, depth, slot, args)? {
        Action::Ready(value) => machine.values.push(value),
        Action::Evaluate(expr) => return machine.push_expression(s, expr, false),
    }
    Ok(())
}

#[inline(never)]
pub(in crate::runtime::vm) fn resume(
    state: &mut Option<Box<State>>,
    s: &mut Session,
    depth: usize,
    slot: usize,
    args: SharedArgs,
) -> Result<Step, EvalError> {
    Ok(match prepare(state, s, depth, slot, args)? {
        Action::Ready(value) => Step::Return(value),
        Action::Evaluate(expr) => Step::Evaluate(expr),
    })
}

enum Action {
    Ready(Expr),
    Evaluate(Expr),
}

#[inline(never)]
fn prepare(
    state: &mut Option<Box<State>>,
    s: &mut Session,
    depth: usize,
    slot: usize,
    args: SharedArgs,
) -> Result<Action, EvalError> {
    let [body] = args.as_slice() else {
        let invalid = s.release_arity_error(&args);
        // The slots survive as children of the residual. Their individual
        // dependencies are independent of the already observed arity.
        restore_arguments(state, depth, slot);
        record(state, s, depth, slot, &invalid);
        return Ok(Action::Ready(invalid));
    };
    let changed = s.release_hold_once(body)?;
    if let Some(records) = marks(state) {
        records.retain_mut(|m| {
            if m.place != Place::Arguments(depth) {
                return true;
            }
            m.place = Place::Operand(slot);
            m.path.pop() == Some(0)
                && changed
                    .as_ref()
                    .is_none_or(|new| project(&mut m.path, body, new))
        });
    }
    Ok(match changed {
        Some(expr) => Action::Evaluate(expr),
        None => Action::Ready(body.clone()),
    })
}
