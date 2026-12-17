//! Evaluate a selected immediate list of small rules without issuing its block.
//! Admission has no cache writes: each key warms only at its ordinary turn.
use super::operand15::{reserve_pushes, unobserved};
use super::*;
use crate::runtime::native_stack_guard::native_stack_headroom;
use crate::runtime::vm::resources::poll_interrupt;
use crate::runtime::{BuiltinDispatch, default_system_attribute_set};
use rum_core::IntValue;

fn rules15_list_args<'a>(
    s: &mut Session,
    name: Symbol,
    value: &'a Expr,
) -> Option<(Symbol, Symbol, &'a [Expr])> {
    let Expr::Call { head, args } = value else {
        return None;
    };
    let Some(&list) = expr_as_symbol(head) else {
        return None;
    };
    if !list.is_system_name("List")
        || list.identity().is_some()
        || !(1..=16).contains(&args.len())
        || s.dynamic_own_values.iter().any(|f| f.symbol == name)
        || !s.definitions.get(&name).is_some_and(|d| {
            d.own_value.is_some()
                && d.delayed_own_value.is_none()
                && d.own_value_guards().is_empty()
                && d.down_values.is_empty()
                && d.sub_values.is_empty()
                && d.up_values.is_empty()
        })
        || s.definitions.get(&list).is_some_and(|d| !d.is_empty())
        || s.attribute_set_for_symbol(&list) != default_system_attribute_set(&list)
        || s.builtin_dispatch_spec_for_symbol(&list)
            .is_some_and(|spec| spec.handler.is_some())
    {
        return None;
    }
    let Expr::Call { head: first, .. } = &args[0] else {
        return None;
    };
    let Some(&rule) = expr_as_symbol(first) else {
        return None;
    };
    if !rule.is_system_name("Rule")
        || rule.identity().is_some()
        || s.attribute_set_for_symbol(&rule) != default_system_attribute_set(&rule)
        || !s
            .builtin_dispatch_spec_for_symbol(&rule)
            .is_some_and(|spec| {
                spec.dispatch != BuiltinDispatch::Ordinary
                    && s.capability_policy().allows(spec.capability)
            })
        || !s.symbol_is_atom_evaluation_stable_uncached(&rule)
        || !matches!(admitted_symbol(s, rule), Ok(Ok(_)))
    {
        return None;
    }
    Some((list, rule, args.as_ref()))
}

fn rules15_pair(s: &Session, pair: &Expr, rule: Symbol) -> Option<(Symbol, i64)> {
    let Expr::Call { head, args } = pair else {
        return None;
    };
    let [
        Expr::Atom(Atom::Symbol(key)),
        Expr::Atom(Atom::Integer(IntValue::Small(n))),
    ] = args.as_ref()
    else {
        return None;
    };
    if expr_as_symbol(head) != Some(&rule)
        || key.is_system()
        || !s.symbol_is_atom_evaluation_stable_uncached(key)
    {
        return None;
    }
    Some((*key, *n))
}

impl Machine {
    #[inline(never)]
    pub(super) fn read_rules15(
        &mut self,
        s: &mut Session,
        name: Symbol,
        value: &Expr,
    ) -> Result<bool, EvalError> {
        let depth = self.frames.len();
        if !unobserved(&self.program, s)
            || depth > 24
            || self.program.max_inline_depth > 8
            || s.resource_limits.recursion_limit < 512
            || !native_stack_headroom(s.resource_limits.native_stack_limit)
                .is_some_and(|n| n >= 512 * 1024)
            || self.check_stack_at(s, depth + 2).is_err()
        {
            return Ok(false);
        }
        let Some((list, rule, items)) = rules15_list_args(s, name, value) else {
            return Ok(false);
        };

        let mut pairs = Vec::with_capacity(items.len());
        for pair in items {
            let Some((key, n)) = rules15_pair(s, pair, rule) else {
                return Ok(false);
            };
            pairs.push((key, n));
        }

        self.active_evaluations.enter(
            depth + 1,
            s.evaluation_epoch,
            Expr::Atom(Atom::Symbol(name)),
        )?;
        self.program.blocks.reserve(1);
        self.program.temporaries.reserve(1);
        self.frames.reserve(1); // Code is already live at the first checked turn.
        let result = (|| {
            let mut rules = Vec::with_capacity(pairs.len());
            poll_interrupt(s)?; // Issue the first Prepared.
            reserve_pushes(&mut self.frames, 2);
            for (i, (key, n)) in pairs.into_iter().enumerate() {
                // Prepared visits the LHS, then pushes the evaluated key.
                for _ in 0..3 {
                    poll_interrupt(s)?;
                }
                s.symbol_is_atom_evaluation_stable(&key);
                reserve_pushes(&mut self.values, i + 1);
                // FinishRule evaluates its immediate RHS and returns a fresh call.
                for _ in 0..5 {
                    poll_interrupt(s)?;
                }
                rules.push(Expr::call(
                    Expr::Atom(Atom::Symbol(rule)),
                    vec![Expr::Atom(Atom::Symbol(key)), Expr::small_integer(n)],
                ));
            }
            // Build the list, complete the symbol and retire its temporary.
            for _ in 0..3 {
                poll_interrupt(s)?;
            }
            self.values
                .push(Expr::call(Expr::Atom(Atom::Symbol(list)), rules));
            Ok(true)
        })();
        self.active_evaluations.leave(depth);
        result
    }

    /// Answer an unobserved `ReplaceAll[atom, rules]` when the rule argument is
    /// a symbol holding the admitted small-rule list and the target atom hits
    /// (or misses) only exact symbol keys. Every other shape falls back to the
    /// ordinary Reconstruction turn.
    #[inline(never)]
    pub(super) fn fast_replace_all_atom(&self, s: &mut Session, args: &[Expr]) -> Option<Expr> {
        let [target, rules] = args else {
            return None;
        };
        let Expr::Atom(Atom::Symbol(rules_name)) = rules else {
            return None;
        };
        let target_atom = match target {
            Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::String(_)) => target,
            Expr::Atom(Atom::Symbol(symbol))
                if s.symbol_is_atom_evaluation_stable_uncached(symbol) =>
            {
                target
            }
            _ => return None,
        };
        if !unobserved(&self.program, s) {
            return None;
        }
        let depth = self.frames.len();
        if depth > 24
            || self.program.max_inline_depth > 8
            || s.resource_limits.recursion_limit < 512
            || !native_stack_headroom(s.resource_limits.native_stack_limit)
                .is_some_and(|n| n >= 512 * 1024)
            || self.check_stack_at(s, depth + 2).is_err()
        {
            return None;
        }
        let own = s.definitions.get(rules_name)?.own_value.as_ref()?.clone();
        let (_, rule, items) = rules15_list_args(s, *rules_name, &own)?;
        let mut matched = None;
        for pair in items {
            let (key, n) = rules15_pair(s, pair, rule)?;
            if matched.is_none()
                && matches!(target_atom, Expr::Atom(Atom::Symbol(symbol)) if *symbol == key)
            {
                matched = Some(Expr::small_integer(n));
            }
        }
        Some(matched.unwrap_or_else(|| target_atom.clone()))
    }
}

#[cfg(test)]
mod tests;
