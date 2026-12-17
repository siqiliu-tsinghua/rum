use super::*;
use crate::associations::data::{
    invalid_association_or_rule_list_message, keyed_entry_forms_from_expr,
    keyed_operator_form_slot_first,
};
use crate::structure_ops::resumable_merge_sort::vm;
use rum_core::Symbol;
use rum_runtime::kernel_api::{
    AssociationEntryForm,
    vm_reconstruct::library::{self, Cursor, Next},
};

#[derive(FrameRootTrace)]
struct Item<T: FrameRootTrace> {
    value: T,
    key: Expr,
}

impl<T: FrameRootTrace> MergeSortItem for Item<T> {
    fn ordering_value(&self) -> &Expr {
        &self.key
    }
}

trait SortOutput<T: FrameRootTrace>: MergeCompletion<Item<T>> {
    const KEYED: bool;
}

#[derive(FrameRootTrace)]
struct Normal {
    head: Expr,
    reverse: bool,
}

impl SortOutput<Expr> for Normal {
    const KEYED: bool = false;
}
impl MergeCompletion<Item<Expr>> for Normal {
    fn complete(self, mut items: Vec<Item<Expr>>) -> Expr {
        if self.reverse {
            items.reverse();
        }
        Expr::call(
            self.head,
            items.into_iter().map(|item| item.value).collect(),
        )
    }
}

#[derive(FrameRootTrace)]
struct Association;

impl SortOutput<AssociationEntryForm> for Association {
    const KEYED: bool = true;
}
impl MergeCompletion<Item<AssociationEntryForm>> for Association {
    fn complete(self, items: Vec<Item<AssociationEntryForm>>) -> Expr {
        render_association_entry_forms_preserving_heads(
            items.into_iter().map(|item| item.value).collect(),
        )
    }
}

#[derive(FrameRootTrace)]
struct Keys<T: FrameRootTrace, C: FrameRootTrace> {
    items: Vec<Item<T>>,
    output: C,
    function: Expr,
    ordering: Option<Expr>,
    index: usize,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let by = matches!(n, "SortBy" | "KeySortBy");
    let keyed = matches!(n, "KeySort" | "KeySortBy");
    if let [f] = args.as_ref() {
        if by {
            return Ok(Next::Done(if keyed {
                keyed_operator_form_slot_first(n, f.clone())
            } else {
                sort_by_operator_form(f)
            }));
        }
    }
    if args.is_empty() || args.len() > 2 + usize::from(by) {
        let value = if keyed {
            let msg = crate::associations::vm::key_sort_arity_message(n, args.len(), by);
            s.invalid_call_with_message(n, &args, "argt", msg)
        } else if n == "ReverseSort" {
            s.invalid_call_with_exact_arg_count(n, &args, 1)
        } else {
            s.invalid_call_with_arg_range(n, &args, 1, 2 + usize::from(by))
        };
        return Ok(Next::Done(value));
    }
    let ordering = args.get(1 + usize::from(by)).cloned();
    let function = by.then(|| args[1].clone());
    if keyed {
        let Some(entries) = keyed_entry_forms_from_expr(&args[0]) else {
            return Ok(Next::Done(s.invalid_call_with_message(
                n,
                &args,
                "invrl",
                invalid_association_or_rule_list_message(&args[0]),
            )));
        };
        let items = entries
            .into_iter()
            .map(|e| Item {
                key: e.key.clone(),
                value: e,
            })
            .collect();
        Ok(prepare(items, Association, function, ordering))
    } else {
        let Expr::Call { head, args: items } = &args[0] else {
            return Ok(Next::Done(invalid_ordering_normal_call(s, n, &args, 1)));
        };
        if function.is_none() && ordering.is_none() {
            let mut values: Vec<Expr> = items.iter().cloned().collect();
            values.sort_by(compare_structural_order);
            if n == "ReverseSort" {
                values.reverse();
            }
            return Ok(Next::Done(Expr::call(head.as_ref().clone(), values)));
        }
        let items = items
            .iter()
            .map(|e| Item {
                key: e.clone(),
                value: e.clone(),
            })
            .collect();
        let output = Normal {
            head: head.as_ref().clone(),
            reverse: n == "ReverseSort",
        };
        Ok(prepare(items, output, function, ordering))
    }
}

fn prepare<T: FrameRootTrace + Send + Sync + 'static, C: SortOutput<T>>(
    items: Vec<Item<T>>,
    output: C,
    function: Option<Expr>,
    ordering: Option<Expr>,
) -> Next {
    match function {
        Some(function) => Next::Run(Box::new(Keys {
            items,
            output,
            function,
            ordering,
            index: 0,
        })),
        None => finish(items, output, ordering),
    }
}

impl<T: FrameRootTrace + Send + Sync + 'static, C: SortOutput<T>> Cursor for Keys<T, C> {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            self.items[self.index].key = value;
            self.index += 1;
        }
        let Some(item) = self.items.get(self.index) else {
            return Ok(finish(self.items, self.output, self.ordering));
        };
        let call = if C::KEYED {
            Expr::call(self.function.clone(), vec![item.key.clone()])
        } else {
            sort_by_key_expression(&self.function, &item.key)
        };
        Ok(Next::Call(call, self))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.items.capacity(), size_of::<Item<T>>());
    }
}

fn finish<T: FrameRootTrace + Send + Sync + 'static, C: SortOutput<T>>(
    mut items: Vec<Item<T>>,
    output: C,
    ordering: Option<Expr>,
) -> Next {
    if let Some(ordering) = ordering {
        let policy = if C::KEYED {
            ComparatorResultPolicy::Custom(crate::associations::vm_key_precedes)
        } else {
            ComparatorResultPolicy::ExactTrue
        };
        return vm::sort(items, ordering, policy, output);
    }
    if C::KEYED {
        items.sort_by(|a, b| compare_expr_canonical(&a.key, &b.key));
    } else {
        items.sort_by(|a, b| compare_structural_order(&a.key, &b.key));
    }
    Next::Done(output.complete(items))
}
