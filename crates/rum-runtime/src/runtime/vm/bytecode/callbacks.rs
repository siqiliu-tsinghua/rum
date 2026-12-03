use super::*;

pub(super) fn slot_index(locals: &[Parameter], index: usize) -> Option<usize> {
    match locals.last() {
        Some(&Parameter::Slot(arity)) if index <= arity => Some(locals.len() - arity + index - 1),
        _ => None,
    }
}

impl Compiler<'_> {
    pub(super) fn callback_block(
        &mut self,
        function: &Expr,
        arity: usize,
    ) -> Result<usize, EvalError> {
        let mut locals = self.locals.to_vec();
        let body = match call_items_with_head(function, &system_expr("Function")) {
            Some([body]) => {
                locals.extend((1..=arity).map(Parameter::Slot));
                body
            }
            Some([params, body]) => {
                let names = call_items_with_head(params, &system_expr("List"))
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
        self.program.block(self.session, body, &locals, false)
    }

    pub(super) fn emit_traversal(
        &mut self,
        mode: Traversal,
        function: &Expr,
        seed: Option<&Expr>,
        source: &Expr,
    ) -> Result<(), EvalError> {
        let arity = if seed.is_some() { 2 } else { 1 };
        let block = self.callback_block(function, arity)?;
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
