//! Both drivers use the same prepared operands. A delayed postfix needs
//! its old value for the result, and append/prepend need its arguments.
//! Consume that read once before constructing the update.
use super::*;
use crate::runtime::kernel_data::rebuild_budget::Budget;

impl HeldUpdateOperation {
    pub(super) fn needs_read(self, target: &HeldUpdateTarget) -> bool {
        matches!(target, HeldUpdateTarget::Association(part) if part.delayed)
            && matches!(
                self,
                Self::Increment | Self::Decrement | Self::AppendTo | Self::PrependTo
            )
    }

    pub(super) fn returns_previous(self) -> bool {
        matches!(self, Self::Increment | Self::Decrement)
    }
}

// Charge only the storage constructed for an Association update. Shared
// input trees and the captured refusal operand already have owners.
struct Builder<'a> {
    budget: Option<Budget<'a>>,
    operand: Option<&'a Expr>,
}

impl Builder<'_> {
    fn copy(&mut self, value: &Expr) -> Result<Expr, EvalError> {
        match &mut self.budget {
            Some(budget) => budget.copy(value),
            None => Ok(value.clone()),
        }
    }

    fn item(&mut self) -> Result<Expr, EvalError> {
        let value = self
            .operand
            .ok_or_else(|| EvalError::VmError("missing update operand".into()))?;
        self.copy(value)
    }

    fn call<const N: usize>(&mut self, head: Expr, args: [Expr; N]) -> Result<Expr, EvalError> {
        let args = if let Some(budget) = &mut self.budget {
            budget.head()?;
            let mut slots = budget.arguments(N)?;
            slots.extend(args);
            slots
        } else {
            Vec::from(args)
        };
        Ok(Expr::call(head, args))
    }

    fn binary(&mut self, head: &'static str, current: Expr) -> Result<Expr, EvalError> {
        let rhs = self.item()?;
        self.call(system_expr(head), [current, rhs])
    }

    fn extend(&mut self, items: SharedArgs, prepend: bool) -> Result<SharedArgs, EvalError> {
        let item = self.item()?;
        let mut values = if let Some(budget) = &mut self.budget {
            let mut slots = budget.arguments(items.len().saturating_add(1))?;
            for (i, value) in items.iter().enumerate() {
                if i % 256 == 0 {
                    budget.poll()?;
                }
                slots.push(budget.copy(value)?);
            }
            slots
        } else {
            items.into_vec()
        };
        if prepend {
            values.insert(0, item);
        } else {
            values.push(item);
        }
        Ok(values.into())
    }
}

impl Session {
    pub(super) fn build_held_update(
        &mut self,
        operation: HeldUpdateOperation,
        target: &mut HeldUpdateTarget,
        current: Expr,
        args: &[Expr],
    ) -> Result<Result<(Expr, HeldUpdateReturn), Expr>, EvalError> {
        use HeldUpdateOperation::*;
        let operator = operation.name();
        let mut builder = match target {
            HeldUpdateTarget::Association(part) => {
                // No held source or raw selectors are needed on resumption.
                part.delayed = false;
                Builder {
                    budget: Some(Budget::new(self)),
                    operand: Some(&part.refusal),
                }
            }
            _ => Builder {
                budget: None,
                operand: args.get(1),
            },
        };
        let result = if operation.returns_previous() {
            HeldUpdateReturn::Previous(builder.copy(&current)?)
        } else {
            HeldUpdateReturn::Updated
        };
        let update = match operation {
            ApplyTo => {
                let head = builder.item()?;
                builder.call(head, [current])?
            }
            AppendTo | PrependTo => {
                let Expr::Call { head, args: items } = current else {
                    let refusal = if builder.budget.is_some() {
                        Some(builder.item()?)
                    } else {
                        None
                    };
                    let args = match target {
                        HeldUpdateTarget::Association(part) => {
                            vec![part.evaluated_target(), part.refusal.clone()]
                        }
                        _ => args.to_vec(),
                    };
                    let held = Expr::call(system_expr(operator), args);
                    self.push_message(
                        operator,
                        "normal",
                        format!("Nonatomic expression expected at position 1 in {held}."),
                    );
                    return Ok(Err(refusal.unwrap_or(held)));
                };
                Expr::call_shared(head, builder.extend(items, operation == PrependTo)?)
            }
            AddTo => builder.binary("Plus", current)?,
            SubtractFrom => builder.binary("Subtract", current)?,
            TimesBy => builder.binary("Times", current)?,
            DivideBy => builder.binary("Divide", current)?,
            Increment | PreIncrement | Decrement | PreDecrement => {
                let delta = if matches!(operation, Decrement | PreDecrement) {
                    -1
                } else {
                    1
                };
                builder.call(system_expr("Plus"), [current, Expr::small_integer(delta)])?
            }
        };
        Ok(Ok((update, result)))
    }
}
