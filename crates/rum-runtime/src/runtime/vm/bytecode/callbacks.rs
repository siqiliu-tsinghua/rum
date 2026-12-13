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
        let block = self.program.block(self.reads, body, &locals, false)?;
        #[cfg(test)]
        {
            self.program.blocks[block].callback_body = true;
            self.program.blocks[block].body_listener =
                self.reads.session.vm_body_compiled(owner, body);
        }
        Ok(block)
    }

    pub(super) fn emit_traversal(
        &mut self,
        name: Symbol,
        mode: Traversal,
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
        if let Some(seed) = seed {
            self.child(seed, 1, false)?;
        }
        if !self.program.tracing && literal_list(source) {
            // The traversal consumes the collection as a single operand.
            self.code.push(Instruction::Push(source.clone()));
        } else {
            self.child(source, arity, false)?;
        }
        let path = if self.program.tracing {
            self.path.clone()
        } else {
            Vec::new()
        };
        self.code.push(Instruction::Each(mode, block, path));
        Ok(())
    }
}
