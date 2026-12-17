use super::*;

pub(super) fn slot_index(locals: &[Parameter], index: usize) -> Option<usize> {
    match locals.last() {
        Some(&Parameter::Slot(arity)) if index <= arity => Some(locals.len() - arity + index - 1),
        _ => None,
    }
}

impl Compiler<'_, '_> {
    pub(super) fn callback_block(
        &mut self,
        function: &Expr,
        arity: usize,
        #[cfg(test)] owner: Symbol,
    ) -> Result<usize, EvalError> {
        let mut locals = self.locals.to_vec();
        let body = match canonical_call_args(function, "Function") {
            Some([body]) => {
                locals.extend((1..=arity).map(Parameter::Slot));
                body
            }
            Some([params, body]) => {
                let names = canonical_call_args(params, "List")
                    .unwrap_or_else(|| std::slice::from_ref(params));
                if names.len() != arity {
                    return Err(error("unexpected Function parameter count"));
                }
                for name in names {
                    locals.push(Parameter::Named(binder(name)?));
                }
                body
            }
            _ => return Err(error("expected a Function callback")),
        };
        if let Expr::Call { head, .. } = function {
            if let Some(name) = expr_as_symbol(head) {
                if self.checked_route(*name)?.and_then(|d| d.opcode) != Some("Function") {
                    return Err(error("unsupported handler or attributes for Function"));
                }
            }
        }
        let block = self
            .program
            .block(self.reads, body, &locals, false, false)?;
        #[cfg(test)]
        {
            self.program.blocks[block].callback_body = true;
            self.program.blocks[block].body_listener =
                self.reads.session.vm_body_compiled(owner, body);
        }
        Ok(block)
    }

    // Each visits level one. All other levels, heads, operator forms
    // and dynamic collections require the installed traversal planner.
    pub(super) fn inline_scan(&mut self, name: Symbol, args: &[Expr]) -> bool {
        let [function, source, levels @ ..] = args else {
            return false;
        };
        if let [level] = levels {
            let one =
                |e: &Expr| matches!(e, Expr::Atom(Atom::Integer(rum_core::IntValue::Small(1))));
            if !one(level) && !matches!(canonical_call_args(level, "List"), Some([n]) if one(n)) {
                return false;
            }
        } else if !levels.is_empty() {
            return false;
        }
        if !self.reads.library(name) {
            return true;
        }
        let unary = match canonical_call_args(function, "Function") {
            Some([_]) => true,
            Some([param, _]) => {
                let names =
                    canonical_call_args(param, "List").unwrap_or(std::slice::from_ref(param));
                matches!(names, [p] if expr_as_symbol(p).is_some_and(|s| !s.is_system()))
            }
            _ => false,
        };
        unary && literal_list(source) && !self.map_needs_application(&args[..2])
    }

    pub(super) fn emit_traversal(
        &mut self,
        name: Symbol,
        mode: Traversal,
        argument_count: usize,
        function: &Expr,
        seed: Option<&Expr>,
        source: &Expr,
    ) -> Result<(), EvalError> {
        let arity = if seed.is_some() { 2 } else { 1 };
        let block = self.callback_block(
            function,
            arity,
            #[cfg(test)]
            name,
        )?;
        #[cfg(not(test))]
        let _ = name;
        let start = self.code.len();
        if let Some(seed) = seed {
            let operand = self.code.len();
            self.child(seed, 1, false)?;
            self.record_range(operand, super::super::profile::Site::Argument);
        }
        if !self.program.tracing && literal_list(source) {
            // The traversal consumes the collection as a single operand.
            self.code.push(Instruction::Push(source.clone()));
        } else {
            let operand = self.code.len();
            self.child(source, arity, false)?;
            self.record_range(operand, super::super::profile::Site::Argument);
        }
        self.record_range(start, super::super::profile::Site::Arguments);
        let path = if self.program.tracing {
            self.path.clone()
        } else {
            Vec::new()
        };
        let issue = self.code.len();
        self.code.push(Instruction::Each(mode, block, path));
        self.record_range(issue, super::super::profile::Site::Guard(argument_count));
        Ok(())
    }
}
