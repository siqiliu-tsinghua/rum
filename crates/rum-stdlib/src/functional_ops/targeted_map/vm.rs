use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
enum Map {
    At {
        operator: Expr,
        current: Expr,
        paths: Vec<MapAtPath>,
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
    if n == "SubsetMap" {
        match prepare_subset_map(s, None, &args, op, expr, spec)? {
            SubsetStep::Done(value) => Ok(Next::Done(value)),
            SubsetStep::Apply(call, state) => Ok(Next::Call(call, Box::new(Map::Subset(state)))),
        }
    } else {
        let paths = match prepare_map_at(s, &args, expr, spec)? {
            MapAtStep::Done(result) => return Ok(Next::Done(result)),
            MapAtStep::Apply(paths) => paths,
        };
        Ok(Next::Run(Box::new(Map::At {
            operator: op.clone(),
            current: expr.clone(),
            paths,
            index: 0,
        })))
    }
}

// A saved native handler starts the same plan and owns the same callback
// state as the VM. Only the suspension transport differs.
pub(super) enum SubsetStep {
    Done(Expr),
    Apply(Expr, SubsetMapEvalState),
}

pub(super) fn prepare_subset_map(
    session: &mut Session,
    head: Option<&Expr>,
    args: &SharedArgs,
    operator: &Expr,
    expr: &Expr,
    spec: &Expr,
) -> Result<SubsetStep, EvalError> {
    let explicit = subset_map_explicit_integer_paths_from_expr(spec);
    let Some(mut plan) = session.subset_positions_for_builtin(expr, spec, explicit.as_deref())?
    else {
        return Ok(SubsetStep::Done(session.invalid_call_with_arg_form(
            "SubsetMap",
            args,
            "expected an exact part specification or list of exact part specifications as the third argument",
        )));
    };
    let mut failure = subset_map_path_compatibility_failure(plan.paths());
    match &mut failure {
        Some(SubsetMapPathFailure::Duplicate(path)) => plan.display_path(path),
        Some(SubsetMapPathFailure::Overlap(left, right)) => {
            plan.display_path(left);
            plan.display_path(right);
        }
        _ => {}
    }
    let failure = failure
        .or_else(|| {
            explicit
                .as_deref()
                .and_then(subset_map_path_compatibility_failure)
        })
        .or_else(|| {
            plan.take_missing().map(|(path, part, target)| {
                SubsetMapPathFailure::Missing(MissingExactPath { path, part, target })
            })
        });
    if let Some(failure) = failure {
        session.push_message("SubsetMap", "path", subset_map_path_message(&failure));
        return Ok(SubsetStep::Done(expr.clone()));
    }
    let (target, paths) = plan.prepare()?;
    let head = head.cloned().unwrap_or_else(|| system_expr("SubsetMap"));
    let fallback = Expr::call_with_shared_args(head, args.clone());
    let Some(parts) = paths
        .iter()
        .map(|path| exact_expr_at_path(&target, path))
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(SubsetStep::Done(fallback));
    };
    // Selection is structural. The operator's own attributes decide
    // whether to evaluate the List, including any RuleDelayed bodies.
    let call = Expr::call(
        operator.clone(),
        vec![Expr::call(system_expr("List"), parts)],
    );
    let state = SubsetMapEvalState {
        expr: target,
        paths,
        fallback,
    };
    Ok(SubsetStep::Apply(call, state))
}

impl Cursor for Map {
    fn advance(self: Box<Self>, session: &mut Session, answer: Option<Expr>) -> library::Result {
        Ok(match *self {
            Self::At {
                operator,
                mut current,
                paths,
                mut index,
            } => {
                if let Some(value) = answer {
                    current = paths[index].store(session, current, value)?;
                    index += 1;
                }
                let Some(path) = paths.get(index) else {
                    return Ok(Next::Done(current));
                };
                let (current, call) = path.prepare(session, current, &operator)?;
                if call.is_none() {
                    index += 1;
                }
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
            Self::At { paths, .. } => {
                v.visit_vm_capacity(paths.capacity(), size_of::<MapAtPath>());
                for path in paths {
                    v.visit_vm_capacity(path.capacity(), size_of::<isize>());
                }
                return;
            }
            Self::Subset(s) => &s.paths,
        };
        v.visit_vm_capacity(paths.capacity(), size_of::<Vec<isize>>());
        for p in paths {
            v.visit_vm_capacity(p.capacity(), size_of::<isize>());
        }
    }
}
