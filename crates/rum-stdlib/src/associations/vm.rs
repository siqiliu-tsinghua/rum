//! Ordered keys, transformed rules and reducers share the feedback return slot.
use super::grouping::IndexedGroups;
use super::*;
use rum_core::SharedArgs;
use rum_runtime::kernel_api::{
    FrameRootTrace, FrameRootVisitor,
    vm_reconstruct::library::{self, Cursor, Next},
};

#[derive(FrameRootTrace)]
enum Output {
    Keys(Vec<AssociationEntryForm>),
    MapList,
    MapRules,
    Count,
    Select(Vec<AssociationEntryForm>),
    Group(Vec<AssociationEntryForm>, Option<Expr>),
    Reduce(Vec<Expr>),
}
#[derive(FrameRootTrace)]
struct Transform {
    items: SharedArgs,
    function: Option<Expr>,
    output: Output,
    answers: Vec<Expr>,
}

fn transform(items: SharedArgs, function: Option<Expr>, output: Output) -> Next {
    Next::Run(Box::new(Transform {
        items,
        function,
        output,
        answers: Vec::new(),
    }))
}
fn reduce(groups: Vec<(Expr, Expr)>, f: Expr) -> Next {
    let (keys, items): (Vec<_>, Vec<_>) = groups.into_iter().unzip();
    transform(items.into(), Some(f), Output::Reduce(keys))
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let head = system_expr(n);
    let next = match (n, args.as_ref()) {
        ("Association", _) => {
            let items = match args.as_ref() {
                [one] => list_items(one).unwrap_or(&args),
                many => many,
            };
            let Some(entries) = parse_association_entry_forms_deep(items) else {
                return Ok(Next::Done(Expr::call_with_shared_args(head, args)));
            };
            let keys = entries.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
            transform(keys.into(), None, Output::Keys(entries))
        }
        ("AssociationMap", [f, data]) => {
            if let Some(items) = list_items(data) {
                transform(items.to_vec().into(), Some(f.clone()), Output::MapList)
            } else if let Some(entries) = association_entry_forms_from_expr(data) {
                let rules = entries
                    .into_iter()
                    .map(association_entry_form_expr)
                    .collect::<Vec<_>>();
                transform(rules.into(), Some(f.clone()), Output::MapRules)
            } else {
                return eval_association_map(s, &head, &args).map(Next::Done);
            }
        }
        ("CountsBy", [data, f]) => {
            let Some(items) = list_items(data) else {
                return eval_counts_by(s, &head, &args).map(Next::Done);
            };
            transform(items.to_vec().into(), Some(f.clone()), Output::Count)
        }
        ("KeySelect", [data, f]) => {
            let Some(entries) = keyed_entry_forms_from_expr(data) else {
                return eval_key_select(s, &head, &args).map(Next::Done);
            };
            let keys = entries.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
            transform(keys.into(), Some(f.clone()), Output::Select(entries))
        }
        ("KeyGroupBy", [data, f, ..]) if args.len() <= 3 => {
            let Some(entries) = association_entry_forms_from_expr(data) else {
                return eval_key_group_by(s, &head, &args).map(Next::Done);
            };
            let keys = entries.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
            transform(
                keys.into(),
                Some(f.clone()),
                Output::Group(entries, args.get(2).cloned()),
            )
        }
        ("Merge", [data, f]) => {
            let parsed = run_with_native_stack_guard(s, |depth| {
                parse_keyed_entries_list_expr_with_diagnostics(data, &depth)
            })?;
            let Ok(collections) = parsed else {
                return eval_merge(s, &head, &args).map(Next::Done);
            };
            let groups = IndexedGroups::collect(collections.into_iter().flatten()).into_entries();
            reduce(
                groups
                    .into_iter()
                    .map(|(k, v)| (k, Expr::call(system_expr("List"), v)))
                    .collect(),
                f.clone(),
            )
        }
        ("KeyUnion", _) => return transforms::vm_union(s, &args),
        ("Catenate" | "Counts", _) => return aggregate::vm::collect_values(s, name, args),
        ("AssociationMap", _) => return eval_association_map(s, &head, &args).map(Next::Done),
        ("KeyGroupBy", _) => return eval_key_group_by(s, &head, &args).map(Next::Done),
        ("CountsBy", _) => return eval_counts_by(s, &head, &args).map(Next::Done),
        ("KeySelect", _) => return eval_key_select(s, &head, &args).map(Next::Done),
        ("Merge", _) => return eval_merge(s, &head, &args).map(Next::Done),
        _ => {
            return Err(EvalError::VmError(format!(
                "unsupported association cursor {name}"
            )));
        }
    };
    Ok(next)
}

impl Cursor for Transform {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            if let (Output::MapRules, Some(f)) = (&self.output, &self.function) {
                super::resumable::vm_report_invalid_association_map_value(
                    s,
                    f,
                    &self.items[self.answers.len()],
                    &value,
                );
            }
            self.answers.push(value);
        }
        if let Some(item) = self.items.get(self.answers.len()) {
            let call = self.function.as_ref().map_or_else(
                || item.clone(),
                |f| Expr::call(f.clone(), vec![item.clone()]),
            );
            return Ok(Next::Call(call, self));
        }
        let values = self.answers;
        Ok(Next::Done(match self.output {
            Output::Keys(entries) => render_association_entry_forms_preserving_heads(
                entries
                    .into_iter()
                    .zip(values)
                    .map(|(mut e, key)| {
                        e.key = key;
                        e
                    })
                    .collect(),
            ),
            Output::MapList => {
                render_association(self.items.into_vec().into_iter().zip(values).collect())
            }
            Output::MapRules => render_association_preserving_rule_heads(&values)
                .unwrap_or_else(|| Expr::call(system_expr("Association"), values)),
            Output::Count => render_association(
                IndexedGroups::collect(values.into_iter().map(|v| (v, ())))
                    .into_entries()
                    .into_iter()
                    .map(|(k, v)| (k, Expr::integer(v.len().into())))
                    .collect(),
            ),
            Output::Select(entries) => render_association_entry_forms_preserving_heads(
                entries
                    .into_iter()
                    .zip(values)
                    .filter_map(|(e, v)| (truthiness_symbol(&v) == Some(true)).then_some(e))
                    .collect(),
            ),
            Output::Group(entries, reducer) => {
                let groups = key_reshape::vm_key_group_by_groups(
                    IndexedGroups::collect(values.into_iter().zip(entries)).into_entries(),
                );
                if let Some(f) = reducer {
                    return Ok(reduce(groups, f));
                }
                render_association(groups)
            }
            Output::Reduce(keys) => render_association(keys.into_iter().zip(values).collect()),
        }))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.answers.capacity(), size_of::<Expr>());
        match &self.output {
            Output::Keys(e) | Output::Select(e) | Output::Group(e, _) => {
                v.visit_vm_capacity(e.capacity(), size_of::<AssociationEntryForm>())
            }
            Output::Reduce(keys) => v.visit_vm_capacity(keys.capacity(), size_of::<Expr>()),
            _ => (),
        }
    }
}

pub(crate) fn key_sort_arity_message(name: &str, count: usize, by: bool) -> String {
    if by {
        resumable::one_to_three_argument_count_message(name, count)
    } else {
        resumable::one_or_two_argument_count_message(name, count)
    }
}
