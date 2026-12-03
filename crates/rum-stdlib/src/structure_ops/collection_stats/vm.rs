use super::*;
use crate::vm_cursors::batch::{Plan, collect};
use rum_core::Symbol;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Next};

#[derive(FrameRootTrace)]
enum Operation {
    Decorate(DecoratedOperation),
    Gather(SharedArgs),
    Deduplicate,
}

#[derive(FrameRootTrace)]
struct Keys {
    head: Expr,
    items: SharedArgs,
    function: Expr,
    operation: Operation,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let head = system_expr(n);
    // For arity, operator forms, invalid entries and counts the native owner
    // returns its diagnostic or residual before entering a key loop.
    let native = match n {
        "MaxBy" => eval_max_by,
        "MinBy" => eval_min_by,
        "MaximalBy" => eval_maximal_by,
        "MinimalBy" => eval_minimal_by,
        "TakeLargestBy" => eval_take_largest_by,
        "TakeSmallestBy" => eval_take_smallest_by,
        "ReverseSortBy" => eval_reverse_sort_by,
        "GatherBy" => eval_gather_by,
        "DeleteDuplicatesBy" => super::super::eval_delete_duplicates_by,
        _ => {
            return Err(EvalError::VmError(format!(
                "unsupported key cursor for {name}"
            )));
        }
    };
    let [
        Expr::Call {
            head: source_head,
            args: items,
        },
        function,
        tail @ ..,
    ] = args.as_ref()
    else {
        return native(s, &head, &args).map(Next::Done);
    };
    let by = match (n, tail) {
        ("MaxBy" | "MinBy", []) if !items.is_empty() => DecoratedOperation::MaxBy {
            select_max: n == "MaxBy",
        },
        ("MaxBy" | "MinBy" | "TakeLargestBy" | "TakeSmallestBy", [count]) => {
            let Some(count) = expr_as_non_negative_usize(count) else {
                return native(s, &head, &args).map(Next::Done);
            };
            DecoratedOperation::TakeBy {
                largest: matches!(n, "MaxBy" | "TakeLargestBy"),
                count,
            }
        }
        ("MaximalBy" | "MinimalBy", []) => DecoratedOperation::ExtremalElementsBy {
            select_max: n == "MaximalBy",
        },
        ("ReverseSortBy", []) => DecoratedOperation::ReverseSortBy,
        ("GatherBy", []) => DecoratedOperation::GatherBy,
        ("DeleteDuplicatesBy", []) => {
            return Ok(collect(Keys {
                head: source_head.as_ref().clone(),
                items: items.clone(),
                function: function.clone(),
                operation: Operation::Deduplicate,
            }));
        }
        _ => return native(s, &head, &args).map(Next::Done),
    };
    let operation = match (by, function) {
        (DecoratedOperation::GatherBy, Expr::Call { head, args })
            if is_system_symbol_name(head, "List") =>
        {
            Operation::Gather(args.clone())
        }
        _ => Operation::Decorate(by),
    };
    Ok(collect(Keys {
        head: if n == "GatherBy" {
            system_expr("List")
        } else {
            source_head.as_ref().clone()
        },
        items: items.clone(),
        function: function.clone(),
        operation,
    }))
}

impl Plan for Keys {
    fn call(&self, index: usize) -> Option<Expr> {
        let (item, function) = if let Operation::Gather(functions) = &self.operation {
            (
                self.items.get(index.checked_div(functions.len())?)?,
                &functions[index % functions.len()],
            )
        } else {
            (self.items.get(index)?, &self.function)
        };
        Some(Expr::call(function.clone(), vec![item.clone()]))
    }

    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        let items = self.items.into_vec();
        Ok(Next::Done(match self.operation {
            Operation::Gather(functions) => {
                if functions.is_empty() {
                    list_expr(items)
                } else {
                    let mut answers = answers.into_iter();
                    let keys = (0..items.len())
                        .map(|_| answers.by_ref().take(functions.len()).collect())
                        .collect();
                    render_hierarchical_gather_by(items, keys)
                }
            }
            Operation::Deduplicate => {
                let mut seen = std::collections::HashSet::new();
                Expr::call(
                    self.head,
                    items
                        .into_iter()
                        .zip(answers)
                        .filter_map(|(item, key)| seen.insert(key).then_some(item))
                        .collect(),
                )
            }
            Operation::Decorate(operation) => {
                let entries = items
                    .into_iter()
                    .zip(answers)
                    .enumerate()
                    .map(|(index, (item, key))| KeyedEntry { item, key, index })
                    .collect();
                finish_decorated_parts(self.head, operation, entries)?
            }
        }))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}
