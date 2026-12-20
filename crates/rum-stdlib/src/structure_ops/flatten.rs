use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlattenDepth {
    Finite(usize),
    Infinity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FlattenSpec {
    Depth(FlattenDepth),
    LevelGroups(Vec<Vec<usize>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FlattenSpecError {
    InvalidDepth,
    InvalidPositiveIntegerList,
    RepeatedLevel(usize),
}

pub(crate) fn eval_flatten(
    session: &mut Session,
    _head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    let args = args.as_ref();
    let expr = match args {
        [expr] | [expr, _] | [expr, _, _] => expr,
        _ => return Ok(session.invalid_call_with_arg_range("Flatten", args, 1, 3)),
    };

    if matches!(expr, Expr::Atom(_)) || association_entries_from_expr(expr).is_some() {
        return Ok(invalid_flatten_normal_expression_call(session, args));
    }

    let (spec, explicit_head) = match args {
        [_] => (FlattenSpec::Depth(FlattenDepth::Infinity), None),
        [_, depth_expr] => {
            let spec = match parse_flatten_spec_with_messages(session, args, depth_expr) {
                Ok(spec) => spec,
                Err(value) => return Ok(value),
            };
            (spec, None)
        }
        [_, depth_expr, head_spec] => {
            let spec = match parse_flatten_spec_with_messages(session, args, depth_expr) {
                Ok(spec) => spec,
                Err(value) => return Ok(value),
            };
            (spec, Some(head_spec))
        }
        _ => unreachable!("arity checked above"),
    };

    Ok(match spec {
        FlattenSpec::Depth(depth) => flatten_same_head(expr, depth, explicit_head),
        FlattenSpec::LevelGroups(groups) => {
            flatten_level_groups(session, args, expr, groups, explicit_head)
        }
    })
}

fn parse_flatten_spec_with_messages(
    session: &mut Session,
    args: &[Expr],
    spec_expr: &Expr,
) -> Result<FlattenSpec, Expr> {
    parse_flatten_spec(spec_expr).map_err(|error| match error {
        FlattenSpecError::InvalidDepth => invalid_flatten_level_call(session, args, spec_expr),
        FlattenSpecError::InvalidPositiveIntegerList => {
            invalid_flatten_positive_integer_list_call(session, args, spec_expr)
        }
        FlattenSpecError::RepeatedLevel(level) => {
            invalid_flatten_repeated_level_call(session, args, level)
        }
    })
}

fn flatten_level_groups(
    session: &mut Session,
    call_args: &[Expr],
    expr: &Expr,
    groups: Vec<Vec<usize>>,
    explicit_head: Option<&Expr>,
) -> Expr {
    let Expr::Call { head, .. } = expr else {
        return expr.clone();
    };
    let target_head = explicit_head.unwrap_or(head.as_ref());
    let depth = flattenable_depth(expr, target_head);

    if let Some(level) = first_excess_level(&groups, depth) {
        return invalid_flatten_depth_call(session, call_args, level, depth);
    }

    flatten_by_level_groups(expr, target_head, complete_level_groups(groups, depth))
}

fn invalid_flatten_level_call(session: &mut Session, args: &[Expr], depth_expr: &Expr) -> Expr {
    let call = Expr::call(system_expr("Flatten"), args.to_vec());
    session.invalid_call_with_message(
            "Flatten",
            args,
            "flev",
            format!(
                "The level argument {depth_expr} in position 2 of {call} should be a non-negative integer or Infinity."
            ),
        )
}

fn invalid_flatten_positive_integer_list_call(
    session: &mut Session,
    args: &[Expr],
    spec_expr: &Expr,
) -> Expr {
    session.invalid_call_with_message(
        "Flatten",
        args,
        "flpi",
        format!(
            "Levels to be flattened together in {spec_expr} should be lists of positive integers."
        ),
    )
}

fn invalid_flatten_repeated_level_call(session: &mut Session, args: &[Expr], level: usize) -> Expr {
    session.invalid_call_with_message(
        "Flatten",
        args,
        "flrep",
        format!("Level {level} should not be repeated."),
    )
}

fn invalid_flatten_depth_call(
    session: &mut Session,
    args: &[Expr],
    level: usize,
    depth: usize,
) -> Expr {
    let call = Expr::call(system_expr("Flatten"), args.to_vec());
    session.invalid_call_with_message(
        "Flatten",
        args,
        "fldep",
        format!(
            "Level {level} exceeds the levels, {depth}, which can be flattened together in {call}."
        ),
    )
}

fn invalid_flatten_normal_expression_call(session: &mut Session, args: &[Expr]) -> Expr {
    session.invalid_call_with_message(
        "Flatten",
        args,
        "normal",
        format!(
            "Nonatomic expression expected at position 1 in {}.",
            Expr::call(system_expr("Flatten"), args.to_vec())
        ),
    )
}

fn parse_flatten_spec(expr: &Expr) -> Result<FlattenSpec, FlattenSpecError> {
    if is_system_symbol_name(expr, "Infinity") {
        return Ok(FlattenSpec::Depth(FlattenDepth::Infinity));
    }
    if let Some(depth) = expr_as_non_negative_usize(expr) {
        return Ok(FlattenSpec::Depth(FlattenDepth::Finite(depth)));
    }

    let Some(items) = list_items(expr) else {
        return Err(FlattenSpecError::InvalidDepth);
    };

    let groups = parse_flatten_level_groups(items)?;
    validate_flatten_level_repetitions(&groups)?;
    Ok(FlattenSpec::LevelGroups(groups))
}

fn parse_flatten_level_groups(items: &[Expr]) -> Result<Vec<Vec<usize>>, FlattenSpecError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }

    if let Some(group) = items.iter().map(expr_as_positive_usize).collect() {
        return Ok(vec![group]);
    }

    items
        .iter()
        .map(|item| {
            let Some(group_items) = list_items(item) else {
                return Err(FlattenSpecError::InvalidPositiveIntegerList);
            };
            if group_items.is_empty() {
                return Err(FlattenSpecError::InvalidPositiveIntegerList);
            }
            group_items
                .iter()
                .map(expr_as_positive_usize)
                .collect::<Option<Vec<_>>>()
                .ok_or(FlattenSpecError::InvalidPositiveIntegerList)
        })
        .collect()
}

fn expr_as_positive_usize(expr: &Expr) -> Option<usize> {
    expr_as_non_negative_usize(expr).filter(|value| *value > 0)
}

fn validate_flatten_level_repetitions(groups: &[Vec<usize>]) -> Result<(), FlattenSpecError> {
    let mut seen = BTreeSet::new();
    for level in groups.iter().flatten() {
        if !seen.insert(*level) {
            return Err(FlattenSpecError::RepeatedLevel(*level));
        }
    }
    Ok(())
}

fn flatten_same_head(expr: &Expr, depth: FlattenDepth, explicit_head: Option<&Expr>) -> Expr {
    let Expr::Call { head, args } = expr else {
        return expr.clone();
    };

    if depth == FlattenDepth::Finite(0) {
        return expr.clone();
    }

    let target_head = explicit_head.unwrap_or(head.as_ref());
    let mut flattened = Vec::new();
    for arg in args {
        flatten_matching_arg(arg, target_head, depth, &mut flattened);
    }

    Expr::call(head.as_ref().clone(), flattened)
}

fn flatten_matching_arg(
    expr: &Expr,
    target_head: &Expr,
    depth: FlattenDepth,
    flattened: &mut Vec<Expr>,
) {
    match depth {
        FlattenDepth::Finite(0) => flattened.push(expr.clone()),
        FlattenDepth::Finite(level) => match expr {
            Expr::Call { head, args } if head.as_ref() == target_head => {
                for arg in args {
                    flatten_matching_arg(
                        arg,
                        target_head,
                        FlattenDepth::Finite(level.saturating_sub(1)),
                        flattened,
                    );
                }
            }
            _ => flattened.push(expr.clone()),
        },
        FlattenDepth::Infinity => match expr {
            Expr::Call { head, args } if head.as_ref() == target_head => {
                for arg in args {
                    flatten_matching_arg(arg, target_head, FlattenDepth::Infinity, flattened);
                }
            }
            _ => flattened.push(expr.clone()),
        },
    }
}

fn flattenable_depth(expr: &Expr, target_head: &Expr) -> usize {
    let Expr::Call { head, args } = expr else {
        return 0;
    };
    if head.as_ref() != target_head {
        return 0;
    }
    if args.is_empty() {
        return 1;
    }

    1 + args
        .iter()
        .map(|arg| flattenable_depth(arg, target_head))
        .min()
        .unwrap_or(0)
}

fn first_excess_level(groups: &[Vec<usize>], depth: usize) -> Option<usize> {
    groups
        .iter()
        .flatten()
        .copied()
        .find(|level| *level > depth)
}

fn complete_level_groups(mut groups: Vec<Vec<usize>>, depth: usize) -> Vec<Vec<usize>> {
    let used = groups.iter().flatten().copied().collect::<BTreeSet<_>>();
    for level in 1..=depth {
        if !used.contains(&level) {
            groups.push(vec![level]);
        }
    }
    groups
}

fn flatten_by_level_groups(expr: &Expr, target_head: &Expr, groups: Vec<Vec<usize>>) -> Expr {
    let Expr::Call { head, .. } = expr else {
        return expr.clone();
    };
    if is_identity_level_groups(&groups) {
        // When no path reaches the requested depth, identity preserves the input.
        return flatten_identity(expr, groups.len())
            .unwrap_or(Cow::Borrowed(expr))
            .into_owned();
    }

    // Completed groups mention each level exactly once. Write each index in
    // group order so every grouping key is a slice of one path per leaf.
    let depth = groups.iter().map(Vec::len).sum();
    let mut slots = vec![0; depth];
    for (slot, level) in groups.iter().flatten().enumerate() {
        slots[level - 1] = slot;
    }
    let mut records = Vec::new();
    collect_flatten_level_records(expr, target_head, &slots, &mut vec![0; depth], &mut records);
    build_flatten_group(head, records.iter().collect(), &groups, 0)
}

// The depth check guarantees matching heads down to the last grouped level.
// Empty calls above the frontier contribute no records. Rebuild only ancestors
// of those gaps and keep any empty calls at the frontier itself as values.
fn flatten_identity(expr: &Expr, depth: usize) -> Option<Cow<'_, Expr>> {
    if depth == 0 {
        return Some(Cow::Borrowed(expr));
    }
    let Expr::Call { head, args } = expr else {
        return None;
    };
    if args.is_empty() {
        return None;
    }
    if depth == 1 {
        return Some(Cow::Borrowed(expr));
    }
    let mut rebuilt = None;
    for (index, arg) in args.iter().enumerate() {
        let child = flatten_identity(arg, depth - 1);
        if rebuilt.is_none() && matches!(child, Some(Cow::Borrowed(_))) {
            continue;
        }
        let children = rebuilt.get_or_insert_with(|| args[..index].to_vec());
        children.extend(child.map(Cow::into_owned));
    }
    match rebuilt {
        None => Some(Cow::Borrowed(expr)),
        Some(children) if children.is_empty() => None,
        Some(mut children) => {
            // ByteCount charges capacity, including any growth past the copied prefix.
            children.shrink_to_fit();
            Some(Cow::Owned(Expr::call(head.as_ref().clone(), children)))
        }
    }
}

struct FlattenRecord<'a> {
    key: Box<[usize]>,
    value: &'a Expr,
}

fn collect_flatten_level_records<'a>(
    expr: &'a Expr,
    target_head: &Expr,
    slots: &[usize],
    path: &mut [usize],
    records: &mut Vec<FlattenRecord<'a>>,
) {
    let Some((&slot, rest)) = slots.split_first() else {
        #[cfg(test)]
        tests::copied_indices(path.len());
        records.push(FlattenRecord {
            key: path.into(),
            value: expr,
        });
        return;
    };

    let Expr::Call { head, args } = expr else {
        return;
    };
    if head.as_ref() != target_head {
        return;
    }

    for (index, arg) in args.iter().enumerate() {
        path[slot] = index;
        collect_flatten_level_records(arg, target_head, rest, path, records);
    }
}

fn build_flatten_group(
    head: &Expr,
    records: Vec<&FlattenRecord<'_>>,
    groups: &[Vec<usize>],
    offset: usize,
) -> Expr {
    let Some((first, others)) = records.split_first() else {
        return Expr::call(head.clone(), Vec::new());
    };
    let Some((group, rest)) = groups.split_first() else {
        return first.value.clone();
    };

    let end = offset + group.len();
    // A single-child shell can pass its whole vector down unchanged.
    if others
        .iter()
        .all(|record| record.key[offset..end] == first.key[offset..end])
    {
        return Expr::call(
            head.clone(),
            vec![build_flatten_group(head, records, rest, end)],
        );
    }

    let mut buckets = BTreeMap::<_, Vec<_>>::new();
    for record in records {
        buckets
            .entry(&record.key[offset..end])
            .or_default()
            .push(record);
    }

    let mut children = Vec::with_capacity(buckets.len());
    for values in buckets.into_values() {
        children.push(build_flatten_group(head, values, rest, end));
    }
    Expr::call(head.clone(), children)
}

fn is_identity_level_groups(groups: &[Vec<usize>]) -> bool {
    groups
        .iter()
        .enumerate()
        .all(|(index, group)| group.as_slice() == [index + 1])
}

#[cfg(test)]
mod tests;
