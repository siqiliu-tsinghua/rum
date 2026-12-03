use super::*;
use crate::functional_ops::arrays::{feedback_tensor, feedback_tensor_result};

pub(super) fn start(s: &mut Session, name: Symbol, args: &SharedArgs) -> Result<Start, EvalError> {
    if name.is_system_name("Inner") {
        return match args.as_ref() {
            [_, left, right] | [_, left, right, _] => {
                Ok(match contraction(s, name, left, right, 0)? {
                    Some(d) => Start::Run(Cursor::Dot(d)),
                    None => Start::Done(residual(name, args)),
                })
            }
            _ => Ok(Start::Done(
                s.invalid_call_with_arg_range("Inner", args, 3, 4),
            )),
        };
    }
    if name.is_system_name("Dot") {
        return match args.as_ref() {
            [] => Ok(Start::Done(residual(name, args))),
            [only] => Ok(Start::Done(only.clone())),
            [left, right, ..] => Ok(match contraction(s, name, left, right, 1)? {
                Some(d) => Start::Run(Cursor::Dot(d)),
                None => Start::Done(residual(name, args)),
            }),
        };
    }
    let (source, order) = match args.as_ref() {
        [source] => (source, 1),
        [source, count] => {
            let Some(order) = expr_as_non_negative_usize(count) else {
                return Ok(Start::Done(
                    crate::structure_ops::invalid_differences_order_call(s, args),
                ));
            };
            (source, order)
        }
        _ => {
            return Ok(Start::Done(s.invalid_call_with_arg_range(
                "Differences",
                args,
                1,
                2,
            )));
        }
    };
    let Some(row) = list_items(source) else {
        return Ok(Start::Done(residual(name, args)));
    };
    Ok(Start::Run(Cursor::Differences(Differences {
        row: row.to_vec(),
        prefix: Vec::new(),
        order,
    })))
}

pub(super) fn difference(s: &Session, d: &mut Differences, answer: Option<Expr>) -> Transition {
    if let Some(value) = answer {
        d.prefix.push(value);
    }
    if d.order > 0 && !d.row.is_empty() {
        if let Some([left, right]) = d.row.get(d.prefix.len()..d.prefix.len() + 2) {
            if let (Some(a), Some(b)) = (expr_as_exact_integer(left), expr_as_exact_integer(right))
            {
                d.prefix.push(Expr::integer(b - a));
                return Ok(Step::Continue);
            }
            let neg = Expr::call(
                system_expr("Times"),
                vec![Expr::small_integer(-1), left.clone()],
            );
            return Ok(call(&system_expr("Plus"), vec![right.clone(), neg]));
        }
        d.row = std::mem::take(&mut d.prefix);
        d.order -= 1;
        return Ok(Step::Continue);
    }
    s.enforce_generated_element_limit_for_count(d.row.len())?;
    Ok(Step::Return(list(std::mem::take(&mut d.row))))
}

fn contraction(
    s: &mut Session,
    name: Symbol,
    left: &Expr,
    right: &Expr,
    operand: usize,
) -> Result<Option<Dot>, EvalError> {
    let (Expr::Call { head, .. }, Expr::Call { head: rh, .. }) = (left, right) else {
        return Ok(None);
    };
    if head != rh {
        return Ok(None);
    }
    let (Some((ls, l)), Some((rs, r))) =
        (feedback_tensor(left, head), feedback_tensor(right, head))
    else {
        return Ok(None);
    };
    let (Some((&lw, lp)), Some((&width, rp))) = (ls.split_last(), rs.split_first()) else {
        return Ok(None);
    };
    if lw != width {
        let tag = if name.is_system_name("Dot") {
            "dot"
        } else {
            "dim"
        };
        let text = format!(
            "Tensor contraction dimensions {lw} and {width} do not match for {left} and {right}."
        );
        if !s
            .messages()
            .iter()
            .any(|m| m.symbol == name.name() && m.tag == tag && m.text == text)
        {
            s.push_message(name.name(), tag, text);
        }
        return Ok(None);
    }
    let shape: Vec<_> = lp.iter().chain(rp).copied().collect();
    let count = |dims: &[usize]| {
        dims.iter()
            .copied()
            .try_fold(1usize, usize::checked_mul)
            .ok_or_else(|| unsupported("tensor dimension overflow"))
    };
    Ok(Some(Dot {
        operand,
        head: head.as_ref().clone(),
        left: l,
        right: r,
        columns: count(rp)?,
        cells: count(&shape)?,
        shape,
        width,
        terms: Vec::new(),
        output: Vec::new(),
        reducing: false,
    }))
}

pub(super) fn dot(
    s: &mut Session,
    name: Symbol,
    args: &SharedArgs,
    d: &mut Dot,
    answer: Option<Expr>,
) -> Transition {
    if let Some(value) = answer {
        if d.reducing {
            d.output.push(value);
            d.reducing = false;
        } else {
            d.terms.push(value);
        }
    }
    let cell = d.output.len();
    if cell == d.cells {
        let value = feedback_tensor_result(&d.head, &d.shape, &d.output);
        if name.is_system_name("Inner") {
            return Ok(Step::Return(value));
        }
        let next = d.operand + 1;
        let Some(right) = args.get(next) else {
            return Ok(Step::Return(value));
        };
        let Some(state) = contraction(s, name, &value, right, next)? else {
            return Ok(Step::Return(residual(name, args)));
        };
        *d = state;
        return Ok(Step::Continue);
    }
    let k = d.terms.len();
    if k == d.width {
        d.reducing = true;
        let reducer = if name.is_system_name("Inner") {
            args.get(3).cloned()
        } else {
            None
        }
        .unwrap_or_else(|| system_expr("Plus"));
        return Ok(call(&reducer, std::mem::take(&mut d.terms)));
    }
    let lhs = &d.left[(cell / d.columns) * d.width + k];
    let rhs = &d.right[k * d.columns + cell % d.columns];
    let operator = if name.is_system_name("Inner") {
        args[0].clone()
    } else {
        system_expr("Times")
    };
    Ok(call(&operator, vec![lhs.clone(), rhs.clone()]))
}
