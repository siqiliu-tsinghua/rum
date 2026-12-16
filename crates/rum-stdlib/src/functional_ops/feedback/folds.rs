use super::*;

fn fallback(name: Symbol, args: &SharedArgs, head: Option<&Expr>) -> Expr {
    match head {
        Some(head) => Expr::call_with_shared_args(head.clone(), args.clone()),
        None => super::residual(name, args),
    }
}

pub(super) fn start(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
    head: Option<&Expr>,
) -> Result<Start, EvalError> {
    let n = name.name();
    let a = args.as_ref();
    let mut secondary = None;
    let mut width = 1;
    let mut tail = 0;
    let mut stride = 1;
    let (function, source, seed) = match (n, a) {
        ("Fold" | "FoldList", [op]) => {
            return Ok(Start::Done(variadic_operator_form(n, vec![op.clone()])));
        }
        ("FoldWhile", [op, test]) => {
            return Ok(Start::Done(variadic_operator_form_with_suffix(
                n,
                vec![op.clone()],
                vec![test.clone()],
            )));
        }
        ("Accumulate", [source]) => (system_expr("Plus"), source, None),
        ("Fold" | "FoldList" | "FoldPair", [op, source]) => (op.clone(), source, None),
        ("Fold" | "FoldList" | "FoldPair", [op, seed, source]) => (op.clone(), source, Some(seed)),
        ("FoldPair", [op, seed, source, project]) => {
            secondary = Some(project.clone());
            (op.clone(), source, Some(seed))
        }
        ("FoldWhile", [op, source, test]) => {
            secondary = Some(test.clone());
            (op.clone(), source, None)
        }
        ("FoldWhile", [op, seed, source, test, options @ ..]) if options.len() <= 2 => {
            secondary = Some(test.clone());
            let arity = super::width(options.first());
            let adjustment = options.get(1).map_or(Some(0), expr_as_signed_isize);
            let (Some(arity), Some(adjustment)) = (arity, adjustment) else {
                let message = "expected a positive integer or All test arity, with an optional signed integer tail adjustment";
                return Ok(Start::Done(s.invalid_call_with_arg_form(n, a, message)));
            };
            width = arity;
            tail = adjustment;
            (op.clone(), source, Some(seed))
        }
        ("SequenceFold" | "SequenceFoldList", [op, seeds, source, ..]) if a.len() <= 4 => {
            (op.clone(), source, Some(seeds))
        }
        _ => {
            let (min, max) = match n {
                "Accumulate" => {
                    return Ok(Start::Done(s.invalid_call_with_exact_arg_count(n, a, 1)));
                }
                "FoldPair" => (2, 4),
                "FoldWhile" => (2, 6),
                "SequenceFold" | "SequenceFoldList" => (3, 4),
                _ => (1, 3),
            };
            return Ok(Start::Done(s.invalid_call_with_arg_range(n, a, min, max)));
        }
    };
    let elements = if n == "Accumulate" {
        sequence_items(source)
    } else {
        items(source)
    };
    let Some(items) = elements else {
        return Ok(Start::Done(fallback(name, args, head)));
    };
    let mut index = 0;
    let history = if n.starts_with("SequenceFold") {
        let Some(seeds) = super::items(&a[1]) else {
            return Ok(Start::Done(fallback(name, args, head)));
        };
        width = seeds.len();
        if let Some(expr) = a.get(3) {
            let Some(arity) = expr_as_non_negative_usize(expr) else {
                return Ok(Start::Done(s.invalid_call_with_arg_form(
                    n,
                    a,
                    "expected a non-negative integer arity as the fourth argument",
                )));
            };
            if arity <= width {
                let message = "expected an arity larger than the seed length in the current first-pass subset";
                return Ok(Start::Done(s.invalid_call_with_arg_form(n, a, message)));
            }
            stride = arity - width;
        }
        seeds.to_vec()
    } else if let Some(seed) = seed {
        vec![seed.clone()]
    } else if let Some(first) = items.first() {
        index = 1;
        vec![first.clone()]
    } else if n == "Accumulate" {
        return Ok(Start::Done(source.clone()));
    } else {
        return Ok(Start::Done(fallback(name, args, head)));
    };
    Ok(Start::Run(Cursor::Fold(Fold {
        function,
        secondary,
        implicit_limit: false,
        end: items.len(),
        items,
        index,
        current: history.last().cloned(),
        history,
        width,
        stride,
        tail,
        phase: Phase::Step,
        output: None,
    })))
}

pub(super) fn advance(
    name: Symbol,
    args: &SharedArgs,
    f: &mut Fold,
    answer: Option<Expr>,
    head: Option<&Expr>,
) -> Transition {
    let n = name.name();
    if let Some(value) = answer {
        match f.phase {
            Phase::Project => {
                f.output = Some(value);
                f.phase = Phase::Step;
            }
            Phase::Predicate => {
                if truthiness_symbol(&value) != Some(true) {
                    if f.tail < 0 {
                        f.history
                            .truncate(f.history.len().saturating_sub(f.tail.unsigned_abs()).max(1));
                        f.current = f.history.last().cloned();
                    }
                    f.end = f.end.min(f.index.saturating_add(f.tail.max(0) as usize));
                    f.phase = Phase::Tail;
                } else {
                    f.phase = Phase::Step;
                }
            }
            _ if n == "FoldPair" => {
                let Some([out, next]) = list_items(&value) else {
                    return Ok(Step::Return(fallback(name, args, head)));
                };
                f.current = Some(next.clone());
                if let Some(project) = &f.secondary {
                    f.phase = Phase::Project;
                    return Ok(call(project, vec![value]));
                }
                f.output = Some(out.clone());
            }
            _ => {
                f.current = Some(value.clone());
                if n != "Fold" {
                    f.history.push(value);
                }
                if n == "FoldWhile" && matches!(f.phase, Phase::Step) {
                    f.phase = Phase::Predicate;
                    return Ok(call(
                        f.secondary
                            .as_ref()
                            .ok_or_else(|| unsupported("missing fold predicate"))?,
                        recent(&f.history, f.width),
                    ));
                }
            }
        }
    }
    if f.end - f.index < f.stride {
        let result = match n {
            "FoldPair" => f
                .output
                .take()
                .unwrap_or_else(|| fallback(name, args, head)),
            "FoldList" | "SequenceFoldList" => list(std::mem::take(&mut f.history)),
            "Accumulate" => {
                let Expr::Call { head, .. } = &args[0] else {
                    return Err(unsupported("invalid Accumulate source"));
                };
                let values = std::mem::take(&mut f.history);
                if let Some(entries) = association_entries_from_expr(&args[0]) {
                    render_association(entries.into_iter().map(|(k, _)| k).zip(values).collect())
                } else {
                    Expr::call(head.as_ref().clone(), values)
                }
            }
            _ => f
                .current
                .take()
                .unwrap_or_else(|| fallback(name, args, head)),
        };
        return Ok(Step::Return(result));
    }
    let mut operands = if n.starts_with("SequenceFold") {
        recent(&f.history, f.width)
    } else {
        vec![
            f.current
                .clone()
                .ok_or_else(|| unsupported("missing fold accumulator"))?,
        ]
    };
    operands.extend_from_slice(&f.items[f.index..f.index + f.stride]);
    f.index += f.stride;
    Ok(call(&f.function, operands))
}
