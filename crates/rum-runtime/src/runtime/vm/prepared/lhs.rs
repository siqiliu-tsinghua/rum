//! Rebuild a definition identity without applying its outer head. Rule syntax
//! has its own traversal policy and may evaluate a pattern-free root.
use super::*;

impl Prepared {
    pub(super) fn visit(
        &mut self,
        s: &mut Session,
        expr: Expr,
        mode: Visit,
        values: &mut Vec<Expr>,
    ) -> Result<(), EvalError> {
        let Expr::Call { head, args } = expr else {
            if matches!(mode, Visit::Definition | Visit::Raw) {
                values.push(expr);
            } else if matches!(mode, Visit::Pattern) {
                self.work.push(Work::Visit(expr, Visit::DefinitionOperand));
            } else {
                self.eval(expr);
            }
            return Ok(());
        };
        let syntax = if matches!(mode, Visit::Rule | Visit::StructuralRule) {
            if matches!(mode, Visit::Rule)
                && !crate::runtime::definitions::vm_contains_pattern(&Expr::call_shared(
                    head.clone(),
                    args.clone(),
                ))
            {
                self.eval(Expr::call_shared(head, args));
                return Ok(());
            }
            crate::runtime::definitions::vm_rule_children(&head, &args)
        } else {
            crate::runtime::definitions::vm_definition_children(&head, args.len(), mode)
        };
        match syntax {
            Children::Hold => values.push(Expr::call_shared(head, args)),
            Children::Ordinary => {
                // A mutation read must capture the outer argument plan even
                // when the head and every operand are already stable.
                let read = matches!(self.work.last(), Some(Work::ReadAssociation(..)));
                if let Some(sym) = expr_as_symbol(&head).filter(|sym| {
                    !read
                        && (s.symbol_is_atom_evaluation_stable(sym)
                            || s.vm_inert_arithmetic_tag(sym))
                }) {
                    let attrs = s.attribute_set_for_symbol(sym);
                    if args.iter().all(|arg| already_prepared_argument(s, arg)) {
                        let args = s.normalize_call_args_shared(&head, args, attrs);
                        let call = Expr::call_shared(head, args);
                        values.push(s.normalize_definition_identity_for_matching(&call, attrs));
                    } else {
                        self.arguments(head.as_ref().clone(), args, attrs, true);
                    }
                } else {
                    self.work.push(Work::DefinitionArgs(args));
                    self.work
                        .push(Work::Visit(head.into_owned(), Visit::DefinitionOperand));
                }
            }
            Children::Structural {
                head: head_mode,
                args: modes,
            } => {
                self.work.push(Work::Build(args.len()));
                for (arg, mode) in args.iter().zip(modes).rev() {
                    self.work.push(Work::Visit(arg.clone(), mode));
                }
                self.work
                    .push(Work::Visit(head.as_ref().clone(), head_mode));
            }
        }
        Ok(())
    }

    pub(super) fn arguments(
        &mut self,
        head: Expr,
        args: SharedArgs,
        attrs: AttributeSet,
        definition: bool,
    ) {
        self.work
            .push(Work::Normalize(head, args.clone(), attrs, definition));
        for (i, raw) in args.iter().enumerate().rev() {
            let plan = plan_argument(attrs, i, raw.clone());
            let mode = match plan.mode {
                CallArgumentMode::Evaluate
                    if definition
                        && crate::runtime::definitions::vm_contains_pattern(&plan.expr) =>
                {
                    Visit::Pattern
                }
                CallArgumentMode::Evaluate if definition => Visit::DefinitionOperand,
                CallArgumentMode::Evaluate => Visit::Eval,
                _ => Visit::Literal,
            };
            // Preserve the wrapper until the prepared position is known:
            // a preceding (possibly suspended) operand can splice or drop.
            let expr = if plan.mode == CallArgumentMode::StrippedUnevaluated {
                raw.clone()
            } else {
                plan.expr
            };
            self.work.push(Work::Visit(expr, mode));
        }
    }
}

/// Such operands have neither a hold escape nor an active pattern child.
/// An ordinary nested call still needs evaluation unless its blank makes it
/// structural and its head has no normalization attributes.
fn already_prepared_argument(s: &mut Session, expr: &Expr) -> bool {
    if crate::runtime::expr_is_self_evaluating_atom(expr) || bare_blank(expr) {
        return true;
    }
    let Expr::Call { head, args } = expr else {
        return false;
    };
    let Some(sym) = expr_as_symbol(head).filter(|sym| !sym.is_system()) else {
        return false;
    };
    !args.is_empty()
        && args.iter().all(bare_blank)
        && s.attribute_set_for_symbol(sym).is_empty()
        && (s.symbol_is_atom_evaluation_stable(sym) || s.vm_inert_arithmetic_tag(sym))
}

fn bare_blank(expr: &Expr) -> bool {
    let blank = match call_items_with_head(expr, &system_expr("Pattern")) {
        Some([Expr::Atom(Atom::Symbol(_)), blank]) => blank,
        _ => expr,
    };
    matches!(call_items_with_head(blank, &system_expr("Blank")), Some([]))
}

pub(in crate::runtime) enum Children {
    Hold,
    Ordinary,
    Structural { head: Visit, args: Vec<Visit> },
}
