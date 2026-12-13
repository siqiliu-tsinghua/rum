//! A VM update retains the same checked owner, Part paths and return convention
//! used by the synchronous commit. The update expression executes as bytecode.
use super::*;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct VmHeldUpdate {
    operation: HeldUpdateOperation,
    target: HeldUpdateTarget,
    result: HeldUpdateReturn,
}

impl VmHeldUpdate {
    pub(in crate::runtime) fn commit(
        self,
        s: &mut Session,
        value: Expr,
    ) -> Result<Expr, EvalError> {
        s.store_held_update(self.operation.name(), self.target, value, self.result)
    }

    pub(in crate::runtime) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        if let HeldUpdateTarget::Part { paths, .. } = &self.target {
            visitor.visit_vm_capacity(paths.capacity(), size_of::<Vec<isize>>());
            for path in paths {
                visitor.visit_vm_capacity(path.capacity(), size_of::<isize>());
            }
        }
    }
}

impl Session {
    pub(in crate::runtime) fn vm_held_update(
        &mut self,
        name: Symbol,
        args: &SharedArgs,
        part: Option<(Symbol, EvaluatedPartSelectors)>,
    ) -> Result<Result<(VmHeldUpdate, Expr), Expr>, EvalError> {
        let operation = match name.name() {
            "AddTo" => HeldUpdateOperation::AddTo,
            "SubtractFrom" => HeldUpdateOperation::SubtractFrom,
            "TimesBy" => HeldUpdateOperation::TimesBy,
            "DivideBy" => HeldUpdateOperation::DivideBy,
            "ApplyTo" => HeldUpdateOperation::ApplyTo,
            "AppendTo" => HeldUpdateOperation::AppendTo,
            "PrependTo" => HeldUpdateOperation::PrependTo,
            "Increment" => HeldUpdateOperation::Increment,
            "Decrement" => HeldUpdateOperation::Decrement,
            "PreIncrement" => HeldUpdateOperation::PreIncrement,
            "PreDecrement" => HeldUpdateOperation::PreDecrement,
            _ => return Err(EvalError::VmError("unsupported update operator".into())),
        };
        let operator = operation.name();
        // The incremental plan accepts only symbols or raw, stable positive
        // Part paths. It cannot replay a selector. Keep its proof, interrupt
        // and rollback guards intact; a miss takes the guest update below.
        if let ("AppendTo", [target, item]) = (operator, args.as_ref()) {
            if let Some(updated) = self.try_incremental_append_to_plain_list(target, item)? {
                return Ok(Err(updated));
            }
        }
        let state = if let Some((owner, selectors)) = part {
            self.current_part_held_update_value(operator, owner, &selectors, args)
        } else if let Some(owner) = self.normalize_symbol_target_expr(&args[0], true) {
            self.current_symbol_held_update_value(operator, owner, args)
        } else {
            self.push_held_update_rvalue_message(operator, &args[0]);
            return Ok(Err(Expr::call_with_shared_args(
                system_expr(operator),
                args.clone(),
            )));
        };
        let (target, current) = match state {
            HeldUpdateCurrent::Immediate(value) => return Ok(Err(value)),
            HeldUpdateCurrent::Ready { target, current } => (target, current),
        };
        let result = if matches!(operator, "Increment" | "Decrement") {
            HeldUpdateReturn::Previous(current.clone())
        } else {
            HeldUpdateReturn::Updated
        };
        let store = VmHeldUpdate {
            operation,
            target,
            result,
        };
        if let (false, Expr::Atom(Atom::Integer(old))) = (self.tracing_enabled, &current) {
            let delta = match (operator, args.get(1)) {
                ("Increment" | "PreIncrement", None) => Some(1),
                ("Decrement" | "PreDecrement", None) => Some(-1),
                ("AddTo", Some(Expr::Atom(Atom::Integer(rhs)))) => rhs.as_i64(),
                _ => None,
            };
            if let Some(sum) = old.as_i64().zip(delta).and_then(|(a, b)| a.checked_add(b)) {
                let value = match crate::runtime::vm::admitted(self, "Plus")? {
                    Ok(_) => Expr::small_integer(sum),
                    Err(denied) => denied,
                };
                return store.commit(self, value).map(Err);
            }
        }
        let update = match (operator, args.get(1)) {
            ("ApplyTo", Some(f)) => Expr::call(f.clone(), vec![current]),
            ("AppendTo" | "PrependTo", Some(item)) => {
                let Expr::Call { head, args: items } = current else {
                    let held = Expr::call_with_shared_args(system_expr(operator), args.clone());
                    self.push_message(
                        operator,
                        "normal",
                        format!("Nonatomic expression expected at position 1 in {held}."),
                    );
                    return Ok(Err(held));
                };
                let mut items = items.into_vec();
                if operator == "AppendTo" {
                    items.push(item.clone());
                } else {
                    items.insert(0, item.clone());
                }
                Expr::call_shared(head, items.into())
            }
            ("Increment" | "PreIncrement" | "Decrement" | "PreDecrement", None) => {
                let delta = if matches!(operator, "Decrement" | "PreDecrement") {
                    -1
                } else {
                    1
                };
                Expr::call(
                    system_expr("Plus"),
                    vec![current, Expr::small_integer(delta)],
                )
            }
            (_, Some(rhs)) => {
                let head = match operator {
                    "AddTo" => "Plus",
                    "SubtractFrom" => "Subtract",
                    "TimesBy" => "Times",
                    "DivideBy" => "Divide",
                    _ => return Err(EvalError::VmError("unsupported update operator".into())),
                };
                Expr::call(system_expr(head), vec![current, rhs.clone()])
            }
            _ => return Err(EvalError::VmError("missing update operand".into())),
        };
        Ok(Ok((store, update)))
    }
}
