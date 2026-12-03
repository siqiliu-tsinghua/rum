use super::*;

pub(super) fn start(s: &mut Session, name: Symbol, args: &SharedArgs) -> Result<Start, EvalError> {
    let n = name.name();
    let a = args.as_ref();
    let mut width = 1;
    let mut secondary = None;
    let implicit = s.resource_limits().evaluation_pass_limit;
    let limit = match (n, a) {
        ("Nest" | "NestList", [op, count]) => {
            return Ok(Start::Done(match expr_as_non_negative_usize(count) {
                Some(count) => nest_operator_form(n, op, count),
                None => s.invalid_call_with_arg_form(
                    n,
                    a,
                    "expected a non-negative integer iteration count",
                ),
            }));
        }
        ("Nest" | "NestList", [_, _, count]) => match expr_as_non_negative_usize(count) {
            Some(count) => count,
            None => {
                return Ok(Start::Done(s.invalid_call_with_arg_form(
                    n,
                    a,
                    "expected a non-negative integer iteration count",
                )));
            }
        },
        ("FixedPoint" | "FixedPointList", [op]) => {
            return Ok(Start::Done(unary_operator_form(n, op)));
        }
        ("FixedPoint" | "FixedPointList", [_, _]) => implicit,
        ("FixedPoint" | "FixedPointList", [_, _, count]) => match expr_as_non_negative_usize(count)
        {
            Some(count) => count,
            None => {
                return Ok(Start::Done(s.invalid_call_with_arg_form(
                    n,
                    a,
                    "expected a non-negative integer iteration limit",
                )));
            }
        },
        ("NestWhile" | "NestWhileList", [op, test]) => {
            return Ok(Start::Done(unary_operator_form_with_tail(
                n,
                op.clone(),
                test.clone(),
            )));
        }
        ("NestWhile" | "NestWhileList", [_, _, test, rest @ ..]) if rest.len() <= 2 => {
            let arity = super::width(rest.first());
            let end = rest
                .get(1)
                .map_or(Some(implicit), expr_as_non_negative_usize);
            let (Some(arity), Some(end)) = (arity, end) else {
                let message = if rest.len() == 1 {
                    "expected All or a positive integer test arity as the fourth argument"
                } else {
                    "expected All or a positive integer test arity followed by a non-negative integer iteration limit"
                };
                return Ok(Start::Done(s.invalid_call_with_arg_form(n, a, message)));
            };
            width = arity;
            secondary = Some(test.clone());
            end
        }
        _ => {
            let (min, max) = if n.starts_with("FixedPoint") {
                (1, 3)
            } else if n.starts_with("NestWhile") {
                (2, 5)
            } else {
                (2, 3)
            };
            return Ok(Start::Done(s.invalid_call_with_arg_range(n, a, min, max)));
        }
    };
    let unlimited =
        n.starts_with("FixedPoint") && a.len() == 2 || n.starts_with("NestWhile") && a.len() < 5;
    Ok(Start::Run(Cursor::Fold(Fold {
        function: a[0].clone(),
        secondary,
        items: Vec::new().into(),
        index: 0,
        end: limit,
        current: Some(a[1].clone()),
        history: vec![a[1].clone()],
        width,
        stride: 1,
        tail: 0,
        phase: Phase::Step,
        output: None,
        implicit_limit: unlimited,
    })))
}

pub(super) fn advance(s: &Session, n: &str, f: &mut Fold, answer: Option<Expr>) -> Transition {
    let finish = |f: &mut Fold| {
        if n.ends_with("List") {
            Ok(Step::Return(list(std::mem::take(&mut f.history))))
        } else {
            f.current
                .take()
                .map(Step::Return)
                .ok_or_else(|| unsupported("missing iteration result"))
        }
    };
    let tested = matches!(f.phase, Phase::Predicate);
    if let Some(value) = answer {
        if tested {
            if truthiness_symbol(&value) != Some(true) {
                return finish(f);
            }
            f.phase = Phase::Step;
        } else {
            f.index += 1;
            let fixed = n.starts_with("FixedPoint");
            let same = f.current.as_ref() == Some(&value);
            if fixed && f.implicit_limit && !same && f.history.contains(&value) {
                return Err(EvalError::EvaluationCycleDetected {
                    expr: value.to_string(),
                });
            }
            if n.ends_with("List") || f.secondary.is_some() || fixed && f.implicit_limit {
                f.history.push(value.clone());
            }
            f.current = Some(value);
            if fixed && same {
                return finish(f);
            }
        }
    }
    if !tested {
        if let Some(test) = &f.secondary {
            f.phase = Phase::Predicate;
            return Ok(call(test, recent(&f.history, f.width)));
        }
    }
    if f.index >= f.end {
        if f.implicit_limit && n != "FixedPointList" {
            return Err(EvalError::EvaluationPassLimitExceeded { limit: f.end });
        }
        return finish(f);
    }
    let limit = s.resource_limits().evaluation_pass_limit;
    if matches!(n, "Nest" | "NestList") && f.index >= limit {
        return Err(EvalError::EvaluationPassLimitExceeded { limit });
    }
    Ok(call(
        &f.function,
        vec![
            f.current
                .clone()
                .ok_or_else(|| unsupported("missing iteration operand"))?,
        ],
    ))
}
