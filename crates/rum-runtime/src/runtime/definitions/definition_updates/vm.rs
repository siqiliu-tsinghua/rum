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
    #[inline(always)]
    pub(in crate::runtime) fn commit(
        self,
        s: &mut Session,
        value: Expr,
    ) -> Result<Expr, EvalError> {
        Ok(self.commit_alternative(s, &value)?.unwrap_or(value))
    }

    // An alternative is either the old postfix selection or a refused RHS.
    pub(in crate::runtime) fn commit_alternative(
        self,
        s: &mut Session,
        updated: &Expr,
    ) -> Result<Option<Expr>, EvalError> {
        s.store_held_update(self.operation.name(), self.target, updated, self.result)
    }

    pub(in crate::runtime) fn is_part(&self) -> bool {
        !matches!(self.target, HeldUpdateTarget::Symbol(_))
    }

    pub(in crate::runtime) fn operation(&self) -> &'static str {
        self.operation.name()
    }

    pub(in crate::runtime) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        if let HeldUpdateTarget::Association(part) = &self.target {
            // The Work stack owns the Box pointer. Its allocation is separate.
            visitor.visit_vm_capacity(1, size_of::<Self>());
            part.visit_capacity(visitor);
        }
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
            self.current_part_held_update_value(operator, owner, &selectors, args)?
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
        let mut store = VmHeldUpdate {
            operation,
            target,
            result: HeldUpdateReturn::Updated,
        };
        if store.needs_read() {
            return Ok(Ok((store, current)));
        }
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
                if operation.returns_previous() {
                    store.result = HeldUpdateReturn::Previous(current);
                }
                return store.commit(self, value).map(Err);
            }
        }
        store.after_read(self, current, args)
    }
}

impl VmHeldUpdate {
    pub(in crate::runtime) fn needs_read(&self) -> bool {
        self.operation.needs_read(&self.target)
    }

    pub(in crate::runtime) fn after_read(
        mut self,
        s: &mut Session,
        current: Expr,
        args: &[Expr],
    ) -> Result<Result<(Self, Expr), Expr>, EvalError> {
        match s.build_held_update(self.operation, &mut self.target, current, args)? {
            Ok((update, result)) => {
                self.result = result;
                Ok(Ok((self, update)))
            }
            Err(value) => Ok(Err(value)),
        }
    }
}
