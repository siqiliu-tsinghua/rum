//! Flat integer operands can skip emission while retaining the ordinary caller's
//! capacities, cache writes, interruption points and fresh result storage.
use super::*;
use crate::runtime::native_stack_guard::native_stack_headroom;
use crate::runtime::vm::bytecode::{Instruction, Program};
use crate::runtime::vm::resources::poll_interrupt;
use rum_core::{IntValue, SharedExpr};
use std::cell::Cell;

thread_local! {
    // The emitter checks the same two physical depths for every flat integer
    // operand. Only an ordinary emission with a Push for every child trains it.
    static EMITTER_HEADROOM: Cell<Option<usize>> = const { Cell::new(None) };
}

fn live_head(session: &Session, name: &Symbol) -> bool {
    session.definitions.get(name).is_none_or(|d| d.is_empty())
        && !session.dynamic_own_values.iter().any(|f| f.symbol == *name)
        && !session.removed_symbols.contains(name)
        && !session.declared_stubs.contains(name)
        && session.attribute_set_for_symbol(name).is_empty()
        && session.builtin_dispatch_spec_for_symbol(name).is_none()
}

pub(in crate::runtime::vm) fn unobserved(program: &Program, session: &Session) -> bool {
    !program.scalar_observed(session)
        && session.monitor_scopes.is_empty()
        && session.engine.debugger_unobserved()
        // The lexical profiler also gates builtin, definition and rule-RHS timing.
        && !crate::runtime::profiling::lexical_profile_enabled()
        && !Session::snapshot_cache_profile_enabled()
}

pub(in crate::runtime::vm) fn take_user_operand(
    slot: &mut Option<Expr>,
) -> Option<(Symbol, SharedExpr, SharedArgs)> {
    let Expr::Call { head, .. } = slot.as_ref()? else {
        return None;
    };
    let name = *expr_as_symbol(head).filter(|name| !name.is_system())?;
    let Expr::Call { head, args } = slot.take()? else {
        return None;
    };
    Some((name, head, args))
}

impl Machine {
    #[inline(never)]
    pub(super) fn push_operand(
        &mut self,
        session: &mut Session,
        expr: Expr,
        top: bool,
    ) -> Result<(), EvalError> {
        let Expr::Call { head, args } = &expr else {
            return self.push_expression_compiled(session, expr, top);
        };
        let Some(name) = expr_as_symbol(head).filter(|name| !name.is_system()) else {
            return self.push_expression_compiled(session, expr, top);
        };
        let depth = self.frames.len() + 1 + usize::from(session.has_up_value_definitions);
        if args.is_empty()
            || !unobserved(&self.program, session)
            || !live_head(session, name)
            || self.check_stack_at(session, depth).is_err()
            || !args
                .iter()
                .all(|a| matches!(a, Expr::Atom(Atom::Integer(IntValue::Small(_)))))
        {
            return self.push_expression_compiled(session, expr, top);
        }
        let Some(room) = native_stack_headroom(session.resource_limits.native_stack_limit) else {
            return self.push_expression_compiled(session, expr, top);
        };
        if EMITTER_HEADROOM.get().is_some_and(|needed| room >= needed) {
            self.program.blocks.reserve(1);
            self.program.temporaries.reserve(1);
            self.push_frame(Frame::Literal(Some(expr)));
            return Ok(());
        }

        let width = args.len();
        self.push_expression_compiled(session, expr, top)?;
        if let Some(Frame::Code(code)) = self.frames.last() {
            let block = &self.program.blocks[code.block];
            // A held child can recover a physical refusal by emitting EvaluateHeld.
            if block.len() == width + 1
                && block.code[..width]
                    .iter()
                    .all(|i| matches!(i, Instruction::Push(_)))
            {
                EMITTER_HEADROOM.set(Some(room));
            }
        }
        Ok(())
    }

    #[inline(never)]
    pub(in crate::runtime::vm) fn issue_operand15(
        &mut self,
        session: &mut Session,
        name: Symbol,
        args: &[Expr],
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<bool, EvalError> {
        if !unobserved(&self.program, session)
            || !live_head(session, &name)
            || (session.has_up_value_definitions
                && self.check_stack_at(session, self.frames.len() + 1).is_err())
        {
            return Ok(false);
        }
        let mut fresh = Vec::with_capacity(args.len());
        for (batch, part) in args.chunks(Self::MAX_SIMPLE_RUN).enumerate() {
            if batch != 0 {
                poll_interrupt(session)?;
            }
            for atom in part {
                let Expr::Atom(Atom::Integer(IntValue::Small(n))) = atom else {
                    return Ok(false);
                };
                fresh.push(Expr::small_integer(*n));
            }
            reserve_pushes(&mut self.values, fresh.len());
        }
        // The Call instruction starts after the last run of integer pushes.
        poll_interrupt(session)?;
        if self.active_evaluations.is_empty() {
            if !session.symbol_is_atom_evaluation_stable(&name) {
                return Ok(false);
            }
            let head = Expr::Atom(Atom::Symbol(name));
            if session.has_up_value_definitions {
                // Integers have no tag candidates. For this symbol head the
                // only effect of call_preparation_metadata is the attribute
                // cache lookup. Keep it, the scan frame and both turns.
                session.cached_attribute_set_for_symbol(&name);
                self.frames.reserve(1);
                poll_interrupt(session)?;
                poll_interrupt(session)?;
            }
            self.values.push(Expr::call(head, fresh));
        } else if let [arg] = fresh.as_slice() {
            self.call_unary(session, name, arg.clone(), profile)?;
        } else {
            self.user_call(session, name, fresh.into(), profile)?;
        }
        Ok(true)
    }
}

/// Preserve the Rust 1.85 high-water capacity of individual value/frame pushes,
/// including a partially filled caller interrupted before the private result.
#[inline]
pub(super) fn reserve_pushes<T>(slots: &mut Vec<T>, additional: usize) {
    let required = slots.len() + additional;
    let mut capacity = slots.capacity();
    if required > capacity {
        while capacity < required {
            capacity = (capacity * 2).max(4);
        }
        slots.reserve_exact(capacity - slots.len());
    }
}

#[cfg(test)]
mod tests;
