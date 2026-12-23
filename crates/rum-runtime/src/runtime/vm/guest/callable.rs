//! A named callback can acquire an ownvalue between compilation and a pull.
//! Resolve the head before any operand which can run guest code.
use super::*;
use crate::runtime::vm::bytecode::{Instruction, Program};

use crate::runtime::vm::prepared::Application;
use crate::runtime::{
    apply_callable_failsafe_wrapper_to_args, apply_callable_operator_wrapper_to_args,
    apply_composition_to_args, invalid_callable_operator_wrapper_argx_symbol, parse_composition,
};

pub(in crate::runtime::vm) fn supported_user_attributes(s: &Session, name: &Symbol) -> bool {
    let mut attrs = s.attribute_set_for_symbol(name);
    for attr in [
        Attribute::Listable,
        Attribute::Flat,
        Attribute::Orderless,
        Attribute::OneIdentity,
        Attribute::Protected,
        Attribute::HoldFirst,
        Attribute::HoldRest,
        Attribute::HoldAll,
        Attribute::HoldAllComplete,
        Attribute::SequenceHold,
        Attribute::SubValuesHoldAll,
    ] {
        attrs.remove(attr);
    }
    attrs.is_empty()
}

/// Only nested user data and inert Derivative applications can share the
/// inline subvalue path. A constructor, including Function, needs a cursor.
pub(in crate::runtime::vm) fn data_owner(expr: &Expr) -> Option<Symbol> {
    let Expr::Call { head, .. } = expr else {
        return None;
    };
    let mut base = head.as_ref();
    while let Expr::Call { head, .. } = base {
        base = head.as_ref();
    }
    expr_as_symbol(base)
        .copied()
        .filter(|n| !n.is_system() || n.identity().is_none() && n.is_system_name("Derivative"))
}

/// Use the definition store's exact candidate positions without allocating
/// a collector on a miss. Only the full scan can select or order matches.
pub(in crate::runtime::vm) fn may_have_tag(s: &Session, args: &[Expr]) -> bool {
    s.has_up_value_definitions
        && args
            .iter()
            .filter_map(crate::runtime::upvalue_tag_symbol_at_position)
            .any(|tag| {
                s.definitions
                    .get(tag)
                    .is_some_and(|d| !d.up_values.is_empty())
            })
}

impl Program {
    pub(in crate::runtime::vm) fn own_value_code(
        &mut self,
        s: &Session,
        name: Symbol,
        value: Expr,
        base: usize,
    ) -> Result<Code, EvalError> {
        let mut code = self.temporary_code(s, value, base, false, None)?;
        code.catch_return = Self::catches_own_return(s, name);
        let block = &mut self.blocks[code.block];
        let end = block.len();
        block.completions.push((
            0,
            end,
            super::super::control::Held::new(&Expr::Atom(Atom::Symbol(name)), &[]),
        ));
        Ok(code)
    }

    #[inline(always)]
    pub(in crate::runtime::vm) fn catches_own_return(s: &Session, name: Symbol) -> bool {
        s.definitions
            .get(&name)
            .is_some_and(|d| d.delayed_own_value.is_some())
    }
}

impl Machine {
    pub(in crate::runtime::vm) fn push_own_value(
        &mut self,
        s: &mut Session,
        name: Symbol,
        value: Expr,
    ) -> Result<(), EvalError> {
        // An immediate scalar binding is already its value. A delayed RHS
        // retains its evaluation boundary, as do traced and metered reads.
        // Symbol-free inert data is also its own value: recompiling and
        // re-executing a large association on every read is what made the
        // default evaluation cache look free by comparison.
        if !self.program.tracing
            && s.resource_limits.evaluation_pass_limit > 1
            && s.current_memory_limit.is_none()
            && s.definitions
                .get(&name)
                .is_none_or(|d| d.delayed_own_value.is_none())
        {
            if crate::runtime::expr_is_self_evaluating_atom(&value) {
                self.values.push(value);
                return Ok(());
            }
            let generation = s.symbol_cache_generation;
            let revision = s.attribute_revision;
            if self
                .closed_own_values
                .iter()
                .any(|&(symbol, stored_generation, stored_revision)| {
                    symbol == name && stored_generation == generation && stored_revision == revision
                })
            {
                self.values.push(value);
                return Ok(());
            }
            // Only a binary first child can start a list of immediate rules.
            if matches!(&value, Expr::Call { args, .. } if matches!(args.first(), Some(Expr::Call { args, .. }) if args.len() == 2))
                && self.read_rules15(s, name, &value)?
            {
                return Ok(());
            }
            if super::closed_data(s, &value) {
                if self.closed_own_values.len() >= 64 {
                    self.closed_own_values.clear();
                }
                self.closed_own_values.push((name, generation, revision));
                self.values.push(value);
                return Ok(());
            }
            if super::unobserved(&self.program, s)
                && super::plain_list_data(&value)
                && s.cached_expr_is_evaluation_stable(&value)
            {
                self.values.push(value);
                return Ok(());
            }
        }
        self.active_evaluations.enter(
            self.frames.len() + 1,
            s.evaluation_epoch,
            Expr::Atom(Atom::Symbol(name)),
        )?;
        let code = self
            .program
            .own_value_code(s, name, value, self.values.len())?;
        self.push_frame(Frame::Code(code));
        Ok(())
    }

    // Used only when all arguments were literal data or already evaluated locals.
    pub(in crate::runtime::vm) fn apply_named_value(
        &mut self,
        s: &mut Session,
        name: Symbol,
        head: Expr,
        args: Vec<Expr>,
    ) -> Result<(), EvalError> {
        // A delayed head can itself pause. Retain the immutable operands
        // until its evaluation returns and we know its plan.
        let code = self
            .program
            .own_value_code(s, name, head, self.values.len())?;
        self.apply_after_head(code, name, args);
        Ok(())
    }

    pub(in crate::runtime::vm) fn apply_package_stub(
        &mut self,
        s: &Session,
        name: Symbol,
        args: Vec<Expr>,
    ) -> Result<(), EvalError> {
        let code = self.program.temporary_code(
            s,
            Expr::Atom(Atom::Symbol(name)),
            self.values.len(),
            false,
            None,
        )?;
        self.apply_after_head(code, name, args);
        Ok(())
    }

    fn apply_after_head(&mut self, mut code: Code, name: Symbol, args: Vec<Expr>) {
        // A compact nested operand normally needs no completion. Only on
        // reheading, transfer its trace site and finish the original call
        // here. Terminal callers already have a completion of their own.
        let mut finish = false;
        if let Some(Frame::Code(parent)) = self.frames.last_mut() {
            let caller = &self.program.blocks[parent.block];
            let owns = caller.completions.get(parent.next_completion).is_some_and(|(_,end,source)| {
                *end == parent.pc && matches!(&source.expr, Expr::Call { head,.. } if expr_as_symbol(head)==Some(&name))
            });
            if !owns {
                if matches!(caller.get(parent.pc), Some(Instruction::TracePass(_))) {
                    parent.pc += 1;
                }
                finish = !(parent.delegated && parent.pc == caller.len());
            }
        }
        let block = &mut self.program.blocks[code.block];
        let source = Expr::call(Expr::Atom(Atom::Symbol(name)), args.clone());
        let start = block.len();
        let end = start + args.len() + 2;
        block.push(Instruction::Guest(Op::PrepareArguments(
            Held::new(&source, &[]),
            end,
        )));
        block.extend((0..args.len()).map(Instruction::Local));
        block.push(Instruction::Guest(Op::Apply(args.len())));
        if finish {
            block
                .completions
                .push((start, end, Held::new(&source, &[])));
        }
        code.locals = args;
        self.push_frame(Frame::Code(code));
    }

    /// The inline plans are ordinary user calls, nested data with no hold
    /// or restoration, and scalar data. The range guard owns revalidation.
    pub(in crate::runtime::vm) fn apply_inline(
        &mut self,
        s: &mut Session,
        function: Expr,
        args: Vec<Expr>,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        if let Expr::Atom(Atom::Symbol(name)) = function {
            if !name.is_system() {
                let mut args = args;
                if args.len() == 1 {
                    if let Some(arg) = args.pop() {
                        drop(args);
                        return self.call_resolved_unary(s, name, arg, profile);
                    }
                }
                return self.general_call(s, name, user_arguments(args), profile);
            }
        }
        let args = user_arguments(args);
        if let Some(name) = data_owner(&function) {
            if s.definitions
                .get(&name)
                .is_some_and(|d| !d.sub_values.is_empty())
                || may_have_tag(s, &args)
            {
                return self.scan_definitions(s, function, args);
            }
        } else if !crate::runtime::expr_is_self_evaluating_atom(&function) {
            return Err(error("invalid inline application"));
        }
        self.values
            .push(Expr::call_with_shared_args(function, args));
        Ok(())
    }

    /// Threading and definition lookup have declined the application. The
    /// shared callable builders return *syntax*, never an evaluated suffix.
    pub(in crate::runtime::vm) fn apply_callable(
        &mut self,
        s: &mut Session,
        app: Application,
        call: Expr,
    ) -> Result<(), EvalError> {
        app.check(s)?;
        let Expr::Call { head, args } = call else {
            return Err(error("invalid callable result slot"));
        };
        if app.data_only() {
            self.values.push(Expr::Call {
                head,
                args: app.restore.unwrap_or(args),
            });
            return Ok(());
        }
        let function = head.into_owned();
        if let Some(value) = s.apply_association_to_args(&function, &args) {
            if s.cached_expr_is_evaluation_stable(&value) {
                self.values.push(value);
                return Ok(());
            }
            return self.scope_step(
                s,
                super::super::scope::Next::Eval(value, super::super::scope::Phase::FunctionResult),
            );
        }
        if super::super::scope::is_status(&function) {
            let next = s.vm_status_call(function, args.into_vec())?;
            return self.scope_step(s, next);
        }
        let body = if let Some(spec) = parse_function(&function) {
            match spec {
                FunctionSpec::SlotBased { body, .. } => substitute_slots(body, &args),
                FunctionSpec::Explicit { params, body, .. } => {
                    if params.len() > args.len() {
                        s.push_message(
                            "Function",
                            "argx",
                            format!(
                                "expected at least {} argument(s), got {}",
                                params.len(),
                                args.len()
                            ),
                        );
                        self.values
                            .push(Expr::call_with_shared_args(function, args));
                        return Ok(());
                    }
                    let bindings = params.into_iter().zip(args).collect();
                    substitute_lexical_bindings(body, &bindings, &BTreeSet::new())
                }
            }
        } else if let Some(spec) = parse_composition(&function) {
            apply_composition_to_args(&spec, &args)
        } else if let Some(invalid) = s.vm_invalid_key_application(&function, &args) {
            self.values.push(invalid);
            return Ok(());
        } else if let Some(body) = apply_callable_operator_wrapper_to_args(&function, &args) {
            body
        } else if let Some(symbol) = invalid_callable_operator_wrapper_argx_symbol(&function, &args)
        {
            s.push_message(
                symbol,
                "argx",
                format!(
                    "{function} called with {} arguments; 1 argument is expected.",
                    args.len()
                ),
            );
            self.values
                .push(Expr::call_with_shared_args(function, args));
            return Ok(());
        } else if let Some(body) = apply_callable_failsafe_wrapper_to_args(&function, &args) {
            body
        } else {
            self.values.push(Expr::call_with_shared_args(
                function,
                app.restore.unwrap_or(args),
            ));
            return Ok(());
        };
        use super::super::scope::{Next, Phase};
        let phase = Phase::FunctionResult;
        #[cfg(test)]
        let phase = if let Some(key) = app.listener {
            // This is the application, not the preparation of its arguments.
            s.vm_issue_key(key, super::super::oracle::Event::Callback)?;
            self.recheck_callers(s)?;
            Phase::ObservedFunction(key)
        } else {
            phase
        };
        self.scope_step(s, Next::Eval(body, phase))
    }
}
