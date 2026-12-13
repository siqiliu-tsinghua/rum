//! A named callback can acquire an ownvalue between compilation and a pull.
//! Resolve the head before any operand which can run guest code.
use super::*;
use crate::runtime::vm::bytecode::{Instruction, Program};

pub(in crate::runtime::vm) fn check_head(s: &Session, head: &Expr) -> Result<(), EvalError> {
    if let Some(name) = expr_as_symbol(head) {
        if !name.is_system() && supported_user_attributes(s, name) {
            return Ok(());
        }
        return Err(error("unsupported attributes or symbolic call head"));
    }
    if data_head(s, head) || subvalue_head(s, head) || super::super::scope::is_status(head) {
        return Ok(());
    }
    let spec = parse_function(head).ok_or_else(|| error("unsupported computed head"))?;
    if !spec.attributes().is_empty() {
        return Err(error("unsupported Function attributes"));
    }
    Ok(())
}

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
    ] {
        attrs.remove(attr);
    }
    attrs.is_empty()
}

fn subvalue_head(s: &Session, head: &Expr) -> bool {
    crate::runtime::base_head_symbol_of_nested_call(head).is_some_and(|n| {
        !n.is_system()
            && s.definitions
                .get(n)
                .is_some_and(|d| !d.sub_values.is_empty())
    })
}

// A compound user head can stay inert only when it has no subvalue machinery.
// Derivative operators are inert system data in rum (the walker never rewrites
// Derivative[1][Sin][x]), so their compound heads are data as well.
fn data_head(s: &Session, expr: &Expr) -> bool {
    // A scalar ownvalue (including a character-class string) is data,
    // not a call to the old System spelling.
    if crate::runtime::expr_is_self_evaluating_atom(expr) {
        return true;
    }
    let Expr::Call { head, .. } = expr else {
        return false;
    };
    if let Some(h) = expr_as_symbol(head) {
        return matches!(h.name(), "Association" | "List" | "Derivative") && h.is_system()
            || !h.is_system()
                && s.attribute_set_for_symbol(h).is_empty()
                && s.definitions.get(h).is_none_or(|d| d.sub_values.is_empty());
    }
    // A derivative operator is inert data and applies at any arity, so a
    // nested Derivative head stays inert too (Derivative[1][Sin][x]).
    crate::runtime::base_head_symbol_of_nested_call(expr)
        .is_some_and(|h| h.is_system_name("Derivative"))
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
        }
        self.active_evaluations.enter(
            self.frames.len() + 1,
            s.evaluation_epoch,
            Expr::Atom(Atom::Symbol(name)),
        )?;
        let code = self
            .program
            .own_value_code(s, name, value, self.values.len())?;
        self.frames.push(Frame::Code(code));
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
        // A delayed head can itself pause. Save its already evaluated operands
        // as locals and apply them only when head evaluation returns.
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
        let block = &mut self.program.blocks[code.block];
        // A named ownvalue can resolve to a data constructor, including for
        // zero operands. Use the same redirect as a non-literal argument list.
        let source = Expr::call(Expr::Atom(Atom::Symbol(name)), args.clone());
        let end = block.len() + args.len() + 2;
        block.push(Instruction::Guest(Op::PrepareArguments(
            Held::new(&source, &[]),
            end,
        )));
        block.extend((0..args.len()).map(Instruction::Local));
        block.push(Instruction::Guest(Op::Apply(args.len())));
        code.locals = args;
        self.frames.push(Frame::Code(code));
    }

    pub(in crate::runtime::vm) fn apply_head(
        &mut self,
        s: &mut Session,
        function: Expr,
        args: Vec<Expr>,
        #[cfg(test)] listener: Option<super::super::oracle::Key>,
    ) -> Result<(), EvalError> {
        if let Some(&name) = expr_as_symbol(&function).filter(|n| !n.is_system()) {
            return match <[Expr; 1]>::try_from(args) {
                Ok([arg]) => self.call_resolved_unary(s, name, arg),
                Err(args) => self.general_call(s, name, user_arguments(args)),
            };
        }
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
            let next = s.vm_status_call(function, args)?;
            return self.scope_step(s, next);
        }
        if subvalue_head(s, &function) {
            self.scan_definitions(s, function, user_arguments(args))?;
            return Ok(());
        }
        if data_head(s, &function) {
            self.values
                .push(Expr::call_with_shared_args(function, user_arguments(args)));
            return Ok(());
        }
        let spec = parse_function(&function).ok_or_else(|| error("unsupported computed head"))?;
        if !spec.attributes().is_empty() {
            return Err(error("unsupported Function attributes"));
        }
        let body = match spec {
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
                    self.values.push(Expr::call(function, args));
                    return Ok(());
                }
                let bindings = params.into_iter().zip(args).collect();
                substitute_lexical_bindings(body, &bindings, &BTreeSet::new())
            }
        };
        use super::super::scope::{Next, Phase};
        let phase = Phase::FunctionResult;
        #[cfg(test)]
        let phase = if let Some(key) = listener {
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
