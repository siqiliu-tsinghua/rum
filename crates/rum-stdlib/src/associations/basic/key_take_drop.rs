use std::collections::HashMap;

use super::*;

const KEY_SELECT_INDEX_THRESHOLD: usize = 16;
const RECURSIVE_KEY_TAKE_DROP_CALL_DEPTH: usize = 16;

enum BoundedTraversal<T> {
    Complete(T),
    Exhausted(T),
}

impl<T> BoundedTraversal<T> {
    fn into_value(self) -> T {
        match self {
            Self::Complete(value) | Self::Exhausted(value) => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyTakeDropInvalid {
    tag: &'static str,
    invalid: Expr,
}

pub(crate) fn eval_key_take(
    session: &mut Session,
    _head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    let args = args.as_ref();
    match args {
        [key_spec] => Ok(keyed_operator_form_slot_first("KeyTake", key_spec.clone())),
        [expr, key_spec] => match keyed_take_drop_result_for_expr(expr, key_spec, true) {
            Ok(value) => Ok(value),
            Err(error) => Ok(session.invalid_call_with_message(
                "KeyTake",
                args,
                error.tag,
                invalid_association_or_rule_list_message(&error.invalid),
            )),
        },
        _ => Ok(session.invalid_call_with_message(
            "KeyTake",
            args,
            "argt",
            one_or_two_argument_count_message("KeyTake", args.len()),
        )),
    }
}

pub(crate) fn eval_key_drop(
    session: &mut Session,
    _head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    let args = args.as_ref();
    match args {
        [key_spec] => Ok(keyed_operator_form_slot_first("KeyDrop", key_spec.clone())),
        [expr, key_spec] => match keyed_take_drop_result_for_expr(expr, key_spec, false) {
            Ok(value) => Ok(value),
            Err(error) => Ok(session.invalid_call_with_message(
                "KeyDrop",
                args,
                error.tag,
                invalid_association_or_rule_list_message(&error.invalid),
            )),
        },
        _ => Ok(session.invalid_call_with_message(
            "KeyDrop",
            args,
            "argt",
            one_or_two_argument_count_message("KeyDrop", args.len()),
        )),
    }
}

fn keyed_take_drop_result_for_expr(
    expr: &Expr,
    key_spec: &Expr,
    keep_selected: bool,
) -> Result<Expr, KeyTakeDropInvalid> {
    let selected_keys = parse_key_spec(key_spec).ok_or_else(|| KeyTakeDropInvalid {
        tag: "invrl",
        invalid: expr.clone(),
    })?;

    keyed_take_drop_result_for_expr_with_front_depth(
        expr,
        &selected_keys,
        keep_selected,
        RECURSIVE_KEY_TAKE_DROP_CALL_DEPTH,
    )
    .into_value()
}

fn keyed_take_drop_result_for_expr_with_front_depth(
    expr: &Expr,
    selected_keys: &[Expr],
    keep_selected: bool,
    remaining_call_depth: usize,
) -> BoundedTraversal<Result<Expr, KeyTakeDropInvalid>> {
    let selection = KeySelection::new(selected_keys);
    match keyed_take_drop_result_for_expr_recursive_bounded(
        expr,
        &selection,
        keep_selected,
        remaining_call_depth,
    ) {
        Some(result) => BoundedTraversal::Complete(result),
        None => BoundedTraversal::Exhausted(keyed_take_drop_result_for_expr_iterative(
            expr,
            &selection,
            keep_selected,
        )),
    }
}

fn keyed_take_drop_result_for_expr_recursive_bounded(
    expr: &Expr,
    selection: &KeySelection<'_>,
    keep_selected: bool,
    remaining_call_depth: usize,
) -> Option<Result<Expr, KeyTakeDropInvalid>> {
    if list_items(expr).is_some_and(|items| items.is_empty()) {
        return Some(Ok(Expr::call(system_expr(heads::structure::LIST), vec![])));
    }

    if let Some(result) = keyed_take_drop_terminal_result(expr, selection, keep_selected) {
        return Some(Ok(result));
    }

    let Some(items) = list_items(expr) else {
        return Some(Err(KeyTakeDropInvalid {
            tag: "invrl",
            invalid: expr.clone(),
        }));
    };
    let child_call_depth = remaining_call_depth.checked_sub(1)?;

    let mut results = Vec::with_capacity(items.len());
    for item in items {
        match keyed_take_drop_result_for_expr_recursive_bounded(
            item,
            selection,
            keep_selected,
            child_call_depth,
        )? {
            Ok(value) => results.push(value),
            Err(error) => {
                return Some(Err(KeyTakeDropInvalid {
                    tag: "invru",
                    invalid: if keep_selected {
                        expr.clone()
                    } else {
                        error.invalid
                    },
                }));
            }
        }
    }

    Some(Ok(Expr::call(system_expr(heads::structure::LIST), results)))
}

#[cfg(test)]
std::thread_local! {
    static SELECTION_KEYS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn selection_iter(keys: &[Expr]) -> impl Iterator<Item = &Expr> {
    let iter = keys.iter();
    #[cfg(test)]
    let iter = iter.inspect(|_| SELECTION_KEYS_READ.set(SELECTION_KEYS_READ.get() + 1));
    iter
}

// This selection is borrowed for the entire synchronous walk, including a
// possible restart in the iterative tail.
enum KeySelection<'a> {
    Linear(&'a [Expr]),
    Indexed(HashMap<&'a Expr, usize>),
}

impl<'a> KeySelection<'a> {
    fn new(keys: &'a [Expr]) -> Self {
        if keys.len() <= KEY_SELECT_INDEX_THRESHOLD {
            return Self::Linear(keys);
        }

        let mut ranks = HashMap::with_capacity(keys.len());
        for key in selection_iter(keys) {
            let next = ranks.len();
            ranks.entry(key).or_insert(next);
        }
        Self::Indexed(ranks)
    }
}

fn keyed_take_drop_terminal_result(
    expr: &Expr,
    selection: &KeySelection<'_>,
    keep_selected: bool,
) -> Option<Expr> {
    let entries = single_rule_or_keyed_entry_forms_from_expr(expr)?;
    let filtered = match (selection, keep_selected) {
        (KeySelection::Linear(keys), true) => {
            let mut taken = Vec::new();
            for selected_key in selection_iter(keys) {
                taken.extend(
                    entries
                        .iter()
                        .filter(|entry| &entry.key == selected_key)
                        .cloned(),
                );
            }
            taken
        }
        (KeySelection::Linear(keys), false) => entries
            .into_iter()
            .filter(|entry| !selection_iter(keys).any(|key| key == &entry.key))
            .collect(),
        (KeySelection::Indexed(ranks), false) => entries
            .into_iter()
            .filter(|entry| !ranks.contains_key(&entry.key))
            .collect(),
        (KeySelection::Indexed(ranks), true) => take_by_rank(entries, ranks),
    };

    Some(render_association_entry_forms_preserving_heads(filtered))
}

fn take_by_rank(
    entries: Vec<AssociationEntryForm>,
    ranks: &HashMap<&Expr, usize>,
) -> Vec<AssociationEntryForm> {
    // Keep dense takes linear. Only allocate one slot per distinct request
    // when the row itself is at least that wide.
    if ranks.len() <= entries.len() {
        let mut slots = vec![None; ranks.len()];
        for entry in entries {
            if let Some(&rank) = ranks.get(&entry.key) {
                slots[rank] = Some(entry);
            }
        }
        return slots.into_iter().flatten().collect();
    }

    // A narrow row pays only for its hits. Stable order among equal ranks
    // lets rendering keep the last rule (including its delayed head).
    let mut hits: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| ranks.get(&entry.key).map(|&rank| (rank, entry)))
        .collect();
    hits.sort_by_key(|&(rank, _)| rank);
    hits.into_iter().map(|(_, entry)| entry).collect()
}

enum KeyTakeDropWork {
    Visit { expr: Expr, is_root: bool },
    FinishList { item_count: usize },
}

#[cold]
#[inline(never)]
fn keyed_take_drop_result_for_expr_iterative(
    expr: &Expr,
    selection: &KeySelection<'_>,
    keep_selected: bool,
) -> Result<Expr, KeyTakeDropInvalid> {
    let root = expr.clone();
    let mut work = vec![KeyTakeDropWork::Visit {
        expr: root.clone(),
        is_root: true,
    }];
    let mut completed = Vec::new();

    while let Some(task) = work.pop() {
        match task {
            KeyTakeDropWork::Visit { expr, is_root } => {
                if list_items(&expr).is_some_and(|items| items.is_empty()) {
                    completed.push(Expr::call(system_expr(heads::structure::LIST), vec![]));
                    continue;
                }

                if let Some(result) =
                    keyed_take_drop_terminal_result(&expr, selection, keep_selected)
                {
                    completed.push(result);
                    continue;
                }

                let Some(items) = list_items(&expr) else {
                    return Err(KeyTakeDropInvalid {
                        tag: if is_root { "invrl" } else { "invru" },
                        invalid: if keep_selected && !is_root {
                            root.clone()
                        } else {
                            expr
                        },
                    });
                };

                let item_count = items.len();
                work.push(KeyTakeDropWork::FinishList { item_count });
                work.extend(
                    items
                        .iter()
                        .rev()
                        .cloned()
                        .map(|expr| KeyTakeDropWork::Visit {
                            expr,
                            is_root: false,
                        }),
                );
            }
            KeyTakeDropWork::FinishList { item_count } => {
                let first_item = completed
                    .len()
                    .checked_sub(item_count)
                    .expect("key take/drop list results remain balanced");
                let items = completed.split_off(first_item);
                completed.push(Expr::call(system_expr(heads::structure::LIST), items));
            }
        }
    }

    match completed.pop() {
        Some(result) if completed.is_empty() => Ok(result),
        _ => panic!("key take/drop traversal completes with one result"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: Vec<Expr>) -> Expr {
        Expr::call(system_expr(heads::structure::LIST), items)
    }

    fn rule(key: &str, value: String, delayed: bool) -> Expr {
        Expr::call(
            system_expr(if delayed { "RuleDelayed" } else { "Rule" }),
            vec![Expr::string(key), Expr::string(value)],
        )
    }

    fn association(entries: Vec<Expr>) -> Expr {
        Expr::call(system_expr("Association"), entries)
    }

    fn terminal(prefix: &str, association_form: bool) -> Expr {
        let entries = vec![
            rule("a", format!("{prefix}-a"), false),
            rule("stay-left", format!("{prefix}-stay-left"), true),
            rule("b", format!("{prefix}-b"), true),
            rule("stay-right", format!("{prefix}-stay-right"), false),
        ];
        if association_form {
            association(entries)
        } else {
            list(entries)
        }
    }

    fn expected_terminal(prefix: &str, keep_selected: bool) -> Expr {
        let entries = if keep_selected {
            vec![
                rule("b", format!("{prefix}-b"), true),
                rule("a", format!("{prefix}-a"), false),
            ]
        } else {
            vec![
                rule("stay-left", format!("{prefix}-stay-left"), true),
                rule("stay-right", format!("{prefix}-stay-right"), false),
            ]
        };
        association(entries)
    }

    fn branched_tree(mut leaf: impl FnMut(&str, bool) -> Expr) -> Expr {
        list(vec![
            list(vec![
                list(vec![
                    leaf("left-left-left", true),
                    leaf("left-left-right", false),
                ]),
                list(vec![
                    leaf("left-right-left", false),
                    leaf("left-right-right", true),
                ]),
            ]),
            list(vec![
                list(vec![
                    leaf("right-left-left", true),
                    leaf("right-left-right", false),
                ]),
                list(vec![
                    leaf("right-right-left", false),
                    leaf("right-right-right", true),
                ]),
            ]),
        ])
    }

    fn fixture() -> Expr {
        branched_tree(terminal)
    }

    fn exact_expected(keep_selected: bool) -> Expr {
        branched_tree(|prefix, _| expected_terminal(prefix, keep_selected))
    }

    fn selected_keys() -> Vec<Expr> {
        vec![
            Expr::string("b"),
            Expr::string("a"),
            Expr::string("missing"),
            Expr::string("a"),
        ]
    }

    #[test]
    fn wide_selection_reads_keys_once_across_rows_and_traversal_fallback() {
        let keys: Vec<_> = (1..=64).map(Expr::small_integer).collect();
        let row = association(vec![rule("miss", "v".into(), false)]);
        let rows = list(vec![row.clone(), list(vec![row; 64])]);
        let empty = association(vec![]);
        let misses = list(vec![empty.clone(), list(vec![empty; 64])]);
        for keep in [true, false] {
            // At 16 keys every miss scans the small slice. At 17 the walk
            // reads it once, even if depth one restarts after the first row.
            for (width, depth, reads) in [
                (16, 16, 65 * 16),
                (17, 16, 17),
                (64, 16, 64),
                (64, 0, 64),
                (64, 1, 64),
            ] {
                SELECTION_KEYS_READ.set(0);
                let result = keyed_take_drop_result_for_expr_with_front_depth(
                    &rows,
                    &keys[..width],
                    keep,
                    depth,
                )
                .into_value()
                .unwrap();
                assert_eq!(&result, if keep { &misses } else { &rows });
                assert_eq!(
                    SELECTION_KEYS_READ.get(),
                    reads,
                    "keep={keep}, width={width}, depth={depth}"
                );
            }
        }
    }

    #[test]
    fn key_take_drop_thresholds_preserve_request_order_and_last_rule_head() {
        for width in [16, 17] {
            let mut keys = vec![Expr::string("b"), Expr::string("a")];
            keys.extend((3..width).map(Expr::small_integer));
            keys.push(Expr::string("b"));
            let spec = list(keys);
            for row_width in [6, 16, 17] {
                let mut rules = vec![
                    rule("a", "old".into(), false),
                    rule("keep", "old".into(), true),
                    rule("b", "b".into(), false),
                ];
                let rest: Vec<_> = (5..row_width)
                    .map(|i| rule(&format!("keep{i}"), i.to_string(), false))
                    .collect();
                rules.extend(rest.clone());
                let a = rule("a", "new".into(), true);
                let keep = rule("keep", "new".into(), false);
                rules.extend([a.clone(), keep.clone()]);
                let rows = list(vec![list(rules.clone()), association(rules), list(vec![])]);

                let taken = association(vec![rule("b", "b".into(), false), a]);
                let dropped = association(std::iter::once(keep).chain(rest).collect());
                for (take, expected) in [(true, taken), (false, dropped)] {
                    assert_eq!(
                        keyed_take_drop_result_for_expr(&rows, &spec, take),
                        Ok(list(vec![expected.clone(), expected, list(vec![])]))
                    );
                }
            }
        }
    }

    #[test]
    fn wide_selection_keeps_invalid_row_message_payloads() {
        let input = invalid_fixture();
        let keys = list((1..=17).map(Expr::small_integer).collect());
        let args = SharedArgs::new(vec![input.clone(), keys]);
        let mut session = Session::new();
        for name in ["KeyTake", "KeyDrop"] {
            let head = system_expr(name);
            let (value, invalid) = if name == "KeyTake" {
                (eval_key_take(&mut session, &head, &args), input.clone())
            } else {
                (
                    eval_key_drop(&mut session, &head, &args),
                    Expr::string("first-invalid-leaf"),
                )
            };
            assert_eq!(
                value.unwrap(),
                Expr::call_with_shared_args(head, args.clone())
            );
            let messages = session.take_messages();
            assert_eq!(messages.len(), 1);
            assert_eq!(messages[0].symbol, name);
            assert_eq!(messages[0].tag, "invru");
            assert_eq!(
                messages[0].text,
                invalid_association_or_rule_list_message(&invalid)
            );
        }
    }

    fn invalid_fixture() -> Expr {
        list(vec![
            list(vec![
                terminal("valid-before-invalid", true),
                list(vec![
                    Expr::string("first-invalid-leaf"),
                    terminal("unvisited-after-invalid", false),
                ]),
            ]),
            list(vec![
                terminal("unvisited-right-left", false),
                terminal("unvisited-right-right", true),
            ]),
        ])
    }

    #[test]
    fn key_take_drop_forced_front_tail_matches_complete_front_for_both_flags() {
        for keep_selected in [true, false] {
            let tail = keyed_take_drop_result_for_expr_with_front_depth(
                &fixture(),
                &selected_keys(),
                keep_selected,
                0,
            );
            assert!(matches!(&tail, BoundedTraversal::Exhausted(_)));
            let tail = tail.into_value();

            let front = keyed_take_drop_result_for_expr_with_front_depth(
                &fixture(),
                &selected_keys(),
                keep_selected,
                16,
            );
            assert!(matches!(&front, BoundedTraversal::Complete(_)));
            let front = front.into_value();

            let expected = Ok(exact_expected(keep_selected));
            assert_eq!(tail, front);
            assert_eq!(tail, expected);
        }
    }

    #[test]
    fn key_take_drop_forced_tail_preserves_invalid_payload_distinction() {
        let fixture = invalid_fixture();
        for keep_selected in [true, false] {
            let tail = keyed_take_drop_result_for_expr_with_front_depth(
                &fixture,
                &selected_keys(),
                keep_selected,
                0,
            );
            assert!(matches!(&tail, BoundedTraversal::Exhausted(_)));
            let tail = tail.into_value();

            let front = keyed_take_drop_result_for_expr_with_front_depth(
                &fixture,
                &selected_keys(),
                keep_selected,
                16,
            );
            assert!(matches!(&front, BoundedTraversal::Complete(_)));
            let front = front.into_value();

            let expected = Err(KeyTakeDropInvalid {
                tag: "invru",
                invalid: if keep_selected {
                    fixture.clone()
                } else {
                    Expr::string("first-invalid-leaf")
                },
            });
            assert_eq!(tail, front);
            assert_eq!(tail, expected);
        }
    }
}
