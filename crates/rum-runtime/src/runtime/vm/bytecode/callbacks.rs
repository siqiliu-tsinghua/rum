use super::*;

pub(super) fn slot_index(locals: &[Parameter], index: usize) -> Option<usize> {
    match locals.last() {
        Some(&Parameter::Slot(arity)) if index <= arity => Some(locals.len() - arity + index - 1),
        _ => None,
    }
}

impl Compiler<'_> {
    pub(super) fn emit_traversal(
        &mut self,
        mode: Traversal,
        function: &Expr,
        seed: Option<&Expr>,
        source: &Expr,
    ) -> Result<(), EvalError> {
        let arity = if seed.is_some() { 2 } else { 1 };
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
        let block = self.program.block(self.session, body, &locals, false)?;
        if let Some(seed) = seed {
            self.child(seed, 1, false)?;
        }
        self.child(source, arity, false)?;
        let path = if self.program.tracing {
            self.path.clone()
        } else {
            Vec::new()
        };
        self.code.push(Instruction::Each(mode, block, path));
        Ok(())
    }
}
