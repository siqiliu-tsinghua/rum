//! Symbolic and list-valued terms produced by iterator reductions.
use super::*;
use crate::runtime::ThreadingDispatch;

pub(in crate::runtime::vm) fn algebraic_term(expr: &Expr) -> bool {
    match expr {
        Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::Symbol(_)) => true,
        Expr::Call { .. } => {
            crate::runtime::base_head_symbol_of_nested_call(expr).is_some_and(|h| {
                !h.is_system() || matches!(h.name(), "Plus" | "Times" | "Power" | "Derivative")
            })
        }
        _ => false,
    }
}

impl Machine {
    pub(in crate::runtime::vm) fn thread_arithmetic(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
    ) -> Result<(), EvalError> {
        if let Err(denied) = admitted_symbol(s, name)? {
            self.values.push(denied);
            return Ok(());
        }
        let head = Expr::Atom(Atom::Symbol(name));
        let attrs = s.attribute_set_for_symbol(&name);
        let args = s.normalize_call_args_shared(&head, args.into(), attrs);
        match s.dispatch_listable_stage(&head, &args, attrs)? {
            ThreadingDispatch::Threaded(expr) => self.push_expression(s, expr, false),
            ThreadingDispatch::Mismatch => {
                self.values.push(Expr::call_with_shared_args(head, args));
                Ok(())
            }
            ThreadingDispatch::NotApplicable => Err(error("expected a listable arithmetic call")),
        }
    }
}
