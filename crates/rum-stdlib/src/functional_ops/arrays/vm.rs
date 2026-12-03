use super::*;
use crate::vm_cursors::batch::{Plan, collect};
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Padding(SharedArgs);

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    if matches!(name.name(), "Array" | "Outer") {
        return generators::vm::start(s, name, &args);
    }
    let n = name.name();
    let head = system_expr(n);
    let native = if n == "ArrayReduce" {
        eval_array_reduce
    } else {
        eval_array_filter
    };
    let [operator, array, radius, rest @ ..] = args.as_ref() else {
        return native(s, &head, &args).map(Next::Done);
    };
    let Some((shape, flat)) = parse_rectangular_list_array(array) else {
        return native(s, &head, &args).map(Next::Done);
    };
    if n == "ArrayReduce" {
        if !rest.is_empty() {
            return native(s, &head, &args).map(Next::Done);
        }
        let Some(spec) = parse_array_reduce_spec(radius, shape.len()) else {
            return native(s, &head, &args).map(Next::Done);
        };
        return array_reduce_batch(operator, &shape, &flat, &spec);
    }
    let Some(spec) = parse_array_filter_spec(radius, shape.len()) else {
        return native(s, &head, &args).map(Next::Done);
    };
    if rest.len() > 1 {
        return native(s, &head, &args).map(Next::Done);
    }
    if let Some(padding) = rest.first() {
        return filter(s, &args, shape, flat, spec, Some(padding));
    }
    match s.vm_array_filter_padding() {
        Some((body, true)) => Ok(Next::Call(body, Box::new(Padding(args)))),
        Some((value, false)) => filter(s, &args, shape, flat, spec, Some(&padding_rule(value))),
        None => filter(s, &args, shape, flat, spec, None),
    }
}
fn padding_rule(value: Expr) -> Expr {
    Expr::call(system_expr("Rule"), vec![system_expr("Padding"), value])
}
impl Cursor for Padding {
    fn advance(self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        let rule = padding_rule(
            answer.ok_or_else(|| EvalError::VmError("missing ArrayFilter padding".into()))?,
        );
        let args = &self.0;
        let (shape, flat) = parse_rectangular_list_array(&args[1])
            .ok_or_else(|| EvalError::VmError("invalid retained filter array".into()))?;
        let spec = parse_array_filter_spec(&args[2], shape.len())
            .ok_or_else(|| EvalError::VmError("invalid retained filter radius".into()))?;
        filter(s, args, shape, flat, spec, Some(&rule))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}
fn filter(
    s: &mut Session,
    args: &SharedArgs,
    shape: Vec<usize>,
    flat: Vec<Expr>,
    spec: ArrayFilterSpec,
    padding: Option<&Expr>,
) -> library::Result {
    let padding = match padding {
        None => ArrayFilterPadding::Uniform(ArrayFilterPaddingLeaf::Fixed),
        Some(p) => match parse_array_filter_padding(p, shape.len()) {
            Some(value) => value,
            None => {
                // A delayed default still reports the original three-argument call.
                let native = options::ArrayFilterOptionWorking {
                    args,
                    operator: &args[0],
                    shape,
                    flat,
                    spec,
                };
                return native.finish(s, Some(p.clone())).map(Next::Done);
            }
        },
    };
    array_filter_batch(&args[0], &shape, &flat, &spec, &padding)
}
impl Plan for TensorCallbackEvalState {
    fn call(&self, i: usize) -> Option<Expr> {
        Some(Expr::call(
            self.operator.clone(),
            vec![self.operator_args.get(i)?.clone()],
        ))
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        Ok(Next::Done(rebuild_tensor_expr(
            &self.output_head,
            &self.output_shape,
            &answers,
        )))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.operator_args.capacity(), size_of::<Expr>());
        v.visit_vm_capacity(self.output_shape.capacity(), size_of::<usize>());
    }
}

fn array_filter_batch(
    operator: &Expr,
    shape: &[usize],
    flat: &[Expr],
    spec: &ArrayFilterSpec,
    padding: &ArrayFilterPadding,
) -> library::Result {
    let list_head = system_expr("List");
    let window_shape = array_filter_window_shape(spec);
    let window_center = array_filter_window_center(spec);
    let axis_trims = window_shape
        .iter()
        .zip(window_center.iter())
        .enumerate()
        .map(|(axis, (window_len, center))| {
            array_filter_axis_trim(padding, axis, *window_len, *center)
        })
        .collect::<Vec<_>>();
    let output_shape = shape
        .iter()
        .zip(axis_trims.iter())
        .map(|(len, (before_trim, after_trim))| len.saturating_sub(before_trim + after_trim))
        .collect::<Vec<_>>();

    let mut operator_args = Vec::new();
    for output_index in enumerate_indices(&output_shape) {
        let center = output_index
            .iter()
            .zip(axis_trims.iter())
            .map(|(index, (before_trim, _after_trim))| index + before_trim)
            .collect::<Vec<_>>();
        let mut window_index = Vec::with_capacity(shape.len());
        let block = build_array_filter_block(
            &list_head,
            flat,
            shape,
            &center,
            spec,
            &window_shape,
            &window_center,
            padding,
            0,
            &mut window_index,
        )
        .ok_or_else(|| EvalError::VmError("invalid ArrayFilter neighborhood".into()))?;
        operator_args.push(block);
    }

    Ok(collect(TensorCallbackEvalState {
        operator: operator.clone(),
        output_head: list_head,
        output_shape,
        operator_args,
    }))
}

fn array_reduce_batch(
    operator: &Expr,
    shape: &[usize],
    flat: &[Expr],
    spec: &ArrayReduceSpec,
) -> library::Result {
    let list_head = system_expr("List");

    let ArrayReduceSpec::Grouped(groups) = spec else {
        return Ok(collect(TensorCallbackEvalState {
            operator: operator.clone(),
            output_head: list_head,
            output_shape: shape.to_vec(),
            operator_args: flat.to_vec(),
        }));
    };

    let rank = shape.len();
    let reduced_dims = groups.iter().flatten().copied().collect::<Vec<_>>();
    let kept_dims = (0..rank)
        .filter(|axis| !reduced_dims.contains(axis))
        .collect::<Vec<_>>();
    let output_shape = kept_dims
        .iter()
        .map(|axis| shape[*axis])
        .collect::<Vec<_>>();
    let kept_indices = enumerate_indices(&output_shape);
    let grouped_shape = groups
        .iter()
        .map(|group| group.iter().map(|axis| shape[*axis]).product())
        .collect::<Vec<_>>();
    let grouped_indices = enumerate_indices(&grouped_shape);

    let mut operator_args = Vec::with_capacity(kept_indices.len());
    for kept_index in kept_indices {
        let mut values = Vec::with_capacity(grouped_indices.len());
        for grouped_index in &grouped_indices {
            let full_index = array_reduce_full_index(
                rank,
                &kept_dims,
                &kept_index,
                groups,
                grouped_index,
                shape,
            );
            let value = tensor_scalar_at(flat, shape, &full_index)
                .ok_or_else(|| EvalError::VmError("invalid ArrayReduce index".into()))?
                .clone();
            values.push(value);
        }

        let operator_arg = rebuild_tensor_expr(&list_head, &grouped_shape, &values);
        operator_args.push(operator_arg);
    }

    Ok(collect(TensorCallbackEvalState {
        operator: operator.clone(),
        output_head: list_head,
        output_shape,
        operator_args,
    }))
}
