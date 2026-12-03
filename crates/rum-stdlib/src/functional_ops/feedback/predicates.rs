use super::*;
use rum_runtime::kernel_api::{CasesTraversalConfig, collect_level_parts_owned};

pub(super) fn start(s: &mut Session, name: Symbol, args: &SharedArgs) -> Result<Start, EvalError> {
    let n = name.name();
    let mut limit = usize::MAX;
    let a = args.as_ref();
    let parts = match (n, a) {
        ("AllTrue" | "AnyTrue" | "NoneTrue", [_]) => return Ok(Start::Done(residual(name, args))),
        ("AllTrue" | "AnyTrue" | "NoneTrue", [source, _, levels @ ..]) if levels.len() <= 1 => {
            let mut config = CasesTraversalConfig::default_cases();
            if let Some(spec) = levels.first() {
                let Some(parsed) = parse_standard_level_spec(spec) else {
                    return Ok(Start::Done(s.invalid_call_with_arg_form(
                        n,
                        a,
                        "expected a standard levelspec as the third argument",
                    )));
                };
                config = config.with_levels(parsed);
            }
            collect_level_parts_owned(source, config, 0).into()
        }
        ("VectorQ" | "MatrixQ", [source] | [source, _]) => {
            let rank = if n == "VectorQ" { 1 } else { 2 };
            let correct =
                crate::predicates::array_shape(source).is_some_and(|shape| shape.len() == rank);
            if !correct || a.len() == 1 {
                return Ok(Start::Done(boolean(correct)));
            }
            let mut leaves = Vec::new();
            crate::predicates::collect_array_leaves(source, &mut leaves);
            leaves.into()
        }
        ("SelectPositions", [source, _, rest @ ..]) if rest.len() <= 1 => {
            let Some(parts) = list_items(source) else {
                return Ok(Start::Done(residual(name, args)));
            };
            if let Some(count) = rest.first() {
                let Some(count) = expr_as_non_negative_usize(count) else {
                    return Ok(Start::Done(s.invalid_call_with_arg_form(
                        n,
                        a,
                        "expected a non-negative integer selection limit",
                    )));
                };
                limit = count;
            }
            parts.to_vec().into()
        }
        ("TakeWhile" | "LengthWhile" | "SelectFirst" | "Select", [criterion]) => {
            return Ok(Start::Done(unary_operator_form_slot_first(n, criterion)));
        }
        ("Select" | "SelectFirst", [_, _, _] | [_, _]) | ("TakeWhile" | "LengthWhile", [_, _]) => {
            let Some(parts) = sequence_items(&a[0]) else {
                if n == "Select" && matches!(a, [Expr::Atom(_), _]) {
                    // This exact arm only validates a limit and builds an operator form.
                    return eval_select(s, &system_expr(n), args).map(Start::Done);
                }
                return Ok(Start::Done(residual(name, args)));
            };
            if n == "Select" && a.len() == 3 && !is_system_symbol_name(&a[2], "Infinity") {
                let Some(count) = expr_as_non_negative_usize(&a[2]) else {
                    return Ok(Start::Done(s.invalid_call_with_arg_form(
                        n,
                        a,
                        "expected a non-negative integer or Infinity selection limit",
                    )));
                };
                limit = count;
            }
            parts
        }
        _ => {
            let (min, max) = match n {
                "MatrixQ" | "VectorQ" | "LengthWhile" | "TakeWhile" => (1, 2),
                "SelectFirst" | "Select" => (1, 3),
                "SelectPositions" | "AllTrue" | "AnyTrue" | "NoneTrue" => (2, 3),
                _ => return Err(unsupported("unknown feedback predicate")),
            };
            return Ok(Start::Done(s.invalid_call_with_arg_range(n, a, min, max)));
        }
    };
    Ok(Start::Run(Cursor::Predicate(Predicate {
        items: parts,
        index: 0,
        limit,
        selected: Vec::new(),
        unknown: false,
    })))
}

fn boolean(truth: bool) -> Expr {
    system_expr(if truth { "True" } else { "False" })
}

pub(super) fn advance(
    s: &Session,
    name: Symbol,
    args: &SharedArgs,
    p: &mut Predicate,
    answer: Option<Expr>,
) -> Transition {
    let n = name.name();
    if let Some(answer) = answer {
        let t = truthiness_symbol(&answer);
        match (n, t) {
            ("AllTrue", Some(false)) | ("NoneTrue", Some(true)) => {
                return Ok(Step::Return(boolean(false)));
            }
            ("AnyTrue", Some(true)) => return Ok(Step::Return(boolean(true))),
            ("AnyTrue" | "AllTrue" | "NoneTrue", None) => p.unknown = true,
            ("VectorQ" | "MatrixQ", t) if t != Some(true) => {
                return Ok(Step::Return(boolean(false)));
            }
            ("LengthWhile" | "TakeWhile", t) if t != Some(true) => return finish(name, args, p),
            ("SelectFirst", Some(true)) => return Ok(Step::Return(p.items[p.index].clone())),
            ("Select" | "SelectPositions", Some(true)) => {
                let len = p.selected.len() + 1;
                if n == "Select" {
                    s.enforce_active_memory_limit_for_projected_bytes(
                        generated_expr_nodes_memory_proxy_bytes(len + 1),
                    )?;
                }
                s.enforce_generated_element_limit_for_count(len)?;
                let item = if n == "SelectPositions" {
                    list(vec![Expr::integer(BigInt::from(p.index + 1))])
                } else {
                    let Expr::Call { args: source, .. } = &args[0] else {
                        return Err(unsupported("missing selection source"));
                    };
                    source[p.index].clone()
                };
                p.selected.push(item);
            }
            _ => (),
        }
        p.index += 1;
    }
    if p.index >= p.items.len() || p.selected.len() >= p.limit {
        return finish(name, args, p);
    }
    if matches!(n, "Select" | "SelectFirst" | "SelectPositions")
        && p.index >= s.resource_limits().iteration_work_limit
    {
        return Err(EvalError::IterationWorkLimitExceeded {
            limit: s.resource_limits().iteration_work_limit,
        });
    }
    Ok(call(&args[1], vec![p.items[p.index].clone()]))
}

fn finish(name: Symbol, args: &SharedArgs, p: &mut Predicate) -> Transition {
    let value = match name.name() {
        "AllTrue" | "AnyTrue" | "NoneTrue" if p.unknown => residual(name, args),
        "AllTrue" | "NoneTrue" | "MatrixQ" | "VectorQ" => boolean(true),
        "AnyTrue" => boolean(false),
        "LengthWhile" => Expr::integer(BigInt::from(p.index)),
        "SelectFirst" => args
            .get(2)
            .cloned()
            .unwrap_or_else(|| Expr::call(system_expr("Missing"), vec![Expr::string("NotFound")])),
        "SelectPositions" => list(std::mem::take(&mut p.selected)),
        "Select" | "TakeWhile" => {
            let Expr::Call { head, args: source } = &args[0] else {
                return Err(unsupported("missing sequence source"));
            };
            let selected = if name.is_system_name("Select") {
                std::mem::take(&mut p.selected)
            } else {
                source[..p.index].to_vec()
            };
            Expr::call(head.as_ref().clone(), selected)
        }
        _ => return Err(unsupported("unknown predicate result")),
    };
    Ok(Step::Return(value))
}
