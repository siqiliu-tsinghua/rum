//! The eager opcodes have already evaluated each operand exactly once. Keep
//! the direct handler for known scalar shapes. A failed shape guard means
//! *prepare*, not an unsupported operand or a different implementation.
use super::*;

fn algebraic_term(expr: &Expr) -> bool {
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

fn scalar(name: Symbol, args: &[Expr]) -> bool {
    match name.name() {
        "Plus" | "Times" => args.iter().all(algebraic_term),
        "Power" => matches!(args, [base, Expr::Atom(Atom::Integer(_))] if algebraic_term(base)),
        "Min" | "Mod" | "Subtract" | "Divide" => args
            .iter()
            .all(|e| matches!(e, Expr::Atom(Atom::Integer(_) | Atom::Rational(_)))),
        _ => args.iter().all(|e| matches!(e, Expr::Atom(_))),
    }
}

// A numeric/string atom cannot carry an upvalue. For an ordinary list
// operand the only possible tag is List itself, never one of its elements.
// Only use this additional guard for heads with no threading or flattening.
fn plain_data(s: &Session, arg: &Expr) -> bool {
    match arg {
        Expr::Call { head, .. } => expr_as_symbol(head).is_some_and(|h| {
            h.is_system_name("List")
                && h.identity().is_none()
                && (!s.has_up_value_definitions
                    || s.definitions.get(h).is_none_or(|d| d.up_values.is_empty()))
        }),
        _ => crate::runtime::expr_is_self_evaluating_atom(arg),
    }
}

/// Literal eager operands have still issued their normal pushes. If there
/// are no substitutions, tags or preparation work, the completion already
/// holds the exact immutable argument vector required by the handler.
#[inline]
pub(in crate::runtime::vm) fn literal_operands(
    completion: Option<&(usize, usize, Held)>,
    pc: usize,
    name: Symbol,
    n: usize,
) -> Option<&SharedArgs> {
    let (_, end, source) = completion?;
    let Expr::Call { head, args } = &source.expr else {
        return None;
    };
    (*end == pc
        && expr_as_symbol(head) == Some(&name)
        && args.len() == n
        && args
            .iter()
            .all(crate::runtime::expr_is_self_evaluating_atom)
        && scalar(name, args))
    .then_some(args)
}

pub(in crate::runtime::vm) fn literal_numeric_head(name: &Symbol) -> bool {
    matches!(
        name.name(),
        "Plus" | "Total" | "Greater" | "Less" | "GreaterEqual" | "LessEqual" | "Equal" | "Unequal"
    )
}

impl Machine {
    pub(in crate::runtime::vm) fn eager_primitive(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        let fast = scalar(name, &args);
        if fast
            && (!s.has_up_value_definitions
                || args
                    .iter()
                    .all(crate::runtime::expr_is_self_evaluating_atom))
            || !fast
                && matches!(name.name(), "Length" | "SameQ")
                && args.iter().all(|arg| plain_data(s, arg))
        {
            self.publish_output_caller(s, name);
            self.values.push(dispatch(s, name, args.into())?);
            return Ok(());
        }
        let attrs = s.attribute_set_for_symbol(&name);
        let head = Expr::Atom(Atom::Symbol(name));
        if !fast {
            let slots = std::iter::repeat((crate::runtime::CallArgumentMode::Evaluate, true));
            let (args, restore) = s.pack_arguments(&head, attrs, args, slots, false)?;
            return self.build(s, name, attrs, args, restore, profile);
        }
        // Scalar shapes cannot splice or thread. Normalize first: Flat can
        // expose a tag that was not a direct operand before flattening.
        let args = s.normalize_call_args_shared(&head, args.into(), attrs);
        if !may_have_tag(s, &args) {
            self.publish_output_caller(s, name);
            self.values.push(dispatch(s, name, args)?);
            return Ok(());
        }
        if matches!(name.name(), "Plus" | "Times" | "Subtract" | "Divide") {
            use super::definitions::{Structural, structural_upvalue};
            match structural_upvalue(s, &head, &args, self.child_profile(profile))? {
                Structural::Hit(rhs) => return self.push_rule_rhs(s, rhs),
                Structural::Miss => {
                    self.publish_output_caller(s, name);
                    self.values.push(dispatch(s, name, args)?);
                    return Ok(());
                }
                Structural::Scan(_) => (),
            }
        }
        self.build(s, name, attrs, args, None, profile)
    }

    /// A literal arrow-free arithmetic or comparison call in an unobserved
    /// canonical session: Plus and comparisons over exact numeric atoms, or
    /// Total over a literal list of them (which Total reduces through Plus at
    /// level one).
    pub(in crate::runtime::vm) fn literal_numeric_call(
        s: &mut Session,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Option<Expr>, EvalError> {
        if name.identity().is_some() {
            return Ok(None);
        }
        let numeric = |items: &[Expr]| {
            items
                .iter()
                .all(|item| matches!(item, Expr::Atom(Atom::Integer(_) | Atom::Rational(_))))
        };
        match name.name() {
            "Plus" if numeric(args) => {
                let Some(handler) = super::super::dispatch::canonical_eager_handler(s, name) else {
                    return Ok(None);
                };
                s.invoke_vm_handler(handler, name, args).map(Some)
            }
            "Greater" | "Less" | "GreaterEqual" | "LessEqual" | "Equal" | "Unequal"
                if args.len() >= 2 && numeric(args) =>
            {
                let Some(handler) = super::super::dispatch::canonical_eager_handler(s, name) else {
                    return Ok(None);
                };
                s.invoke_vm_handler(handler, name, args).map(Some)
            }
            "Total" => {
                let [Expr::Call { head, args: items }] = args.as_ref() else {
                    return Ok(None);
                };
                let Expr::Atom(Atom::Symbol(list)) = head.as_ref() else {
                    return Ok(None);
                };
                if !list.is_system_name("List")
                    || list.identity().is_some()
                    || !numeric(items)
                    || s.attribute_set_for_symbol(list)
                        != crate::runtime::default_system_attribute_set(list)
                    || !s.symbol_is_atom_evaluation_stable(list)
                    || s.definitions.contains_key(list)
                    || s.builtin_dispatch_spec_for_symbol(list).is_some()
                    || super::super::dispatch::canonical_eager_handler(s, name).is_none()
                {
                    return Ok(None);
                }
                let plus = Symbol::system("Plus");
                let Some(handler) = super::super::dispatch::canonical_eager_handler(s, plus) else {
                    return Ok(None);
                };
                s.invoke_vm_handler(handler, plus, items).map(Some)
            }
            _ => Ok(None),
        }
    }
}
