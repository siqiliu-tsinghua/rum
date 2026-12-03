use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
enum Map {
    At {
        operator: Expr,
        current: Expr,
        paths: Vec<Vec<isize>>,
        index: usize,
    },
    Subset(SubsetMapEvalState),
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let (op, expr, spec) = match args.as_ref() {
        [op, spec] => {
            return Ok(Next::Done(unary_operator_form_with_tail(
                n,
                op.clone(),
                spec.clone(),
            )));
        }
        [op, expr, spec] => (op, expr, spec),
        _ => return Ok(Next::Done(s.invalid_call_with_arg_range(n, &args, 2, 3))),
    };
    let subset = n == "SubsetMap";
    let paths = if subset {
        subset_map_paths_from_expr(expr, spec)
    } else {
        exact_position_paths_from_expr(expr, spec)
    };
    let Some(paths) = paths else {
        return Ok(Next::Done(s.invalid_call_with_arg_form(n, &args, "expected an exact part specification or list of exact part specifications as the third argument")));
    };
    if subset {
        let explicit = subset_map_explicit_integer_paths_from_expr(spec);
        if let Some(failure) = subset_map_path_failure(expr, &paths, explicit.as_deref()) {
            s.push_message(n, "path", subset_map_path_message(&failure));
            return Ok(Next::Done(expr.clone()));
        }
        let fallback = Expr::call_with_shared_args(system_expr(n), args.clone());
        let Some(parts) = paths
            .iter()
            .map(|p| exact_expr_at_path(expr, p))
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(Next::Done(fallback));
        };
        let call = Expr::call(op.clone(), vec![Expr::call(system_expr("List"), parts)]);
        Ok(Next::Call(
            call,
            Box::new(Map::Subset(SubsetMapEvalState {
                expr: expr.clone(),
                paths,
                fallback,
            })),
        ))
    } else {
        if let Some(explicit) = map_at_explicit_integer_paths_from_expr(spec) {
            if let Some(missing) = first_missing_exact_path(expr, &explicit) {
                push_missing_part_message(s, n, "partw", &missing);
                return Ok(Next::Done(expr.clone()));
            }
        }
        Ok(Next::Run(Box::new(Map::At {
            operator: op.clone(),
            current: expr.clone(),
            paths,
            index: 0,
        })))
    }
}

impl Cursor for Map {
    fn advance(self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        Ok(match *self {
            Self::At {
                operator,
                mut current,
                paths,
                mut index,
            } => {
                if let Some(value) = answer {
                    current = replace_exact_path(current, &paths[index], value);
                    index += 1;
                }
                let Some(path) = paths.get(index) else {
                    return Ok(Next::Done(current));
                };
                let part = exact_expr_at_path(&current, path);
                if part.is_none() {
                    index += 1;
                }
                let call = part.map(|value| Expr::call(operator.clone(), vec![value]));
                let cursor = Box::new(Self::At {
                    operator,
                    current,
                    paths,
                    index,
                });
                match call {
                    Some(expr) => Next::Call(expr, cursor),
                    None => Next::Run(cursor),
                }
            }
            Self::Subset(state) => {
                let Some(Expr::Call { args, .. }) = answer else {
                    return Ok(Next::Done(state.fallback));
                };
                if args.len() != state.paths.len() {
                    return Ok(Next::Done(state.fallback));
                }
                let mut current = state.expr;
                for (path, value) in state.paths.iter().zip(args.into_iter()) {
                    current = replace_exact_path(current, path, value);
                }
                Next::Tail(current)
            }
        })
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        let paths = match self {
            Self::At { paths, .. } => paths,
            Self::Subset(s) => &s.paths,
        };
        v.visit_vm_capacity(paths.capacity(), size_of::<Vec<isize>>());
        for p in paths {
            v.visit_vm_capacity(p.capacity(), size_of::<isize>());
        }
    }
}
