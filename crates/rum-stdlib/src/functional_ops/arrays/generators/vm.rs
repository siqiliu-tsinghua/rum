use super::*;
use crate::vm_cursors::batch::{Plan, collect};
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Next};

pub(crate) fn start(s: &mut Session, name: Symbol, args: &SharedArgs) -> library::Result {
    if name.is_system_name("Outer") {
        outer(s, args)
    } else {
        array(s, args)
    }
}

fn array(s: &mut Session, args: &SharedArgs) -> library::Result {
    let head = system_expr("Array");
    let (operator, dims, tail) = match args.as_ref() {
        [operator, dims, tail @ ..] if tail.len() <= 2 => (operator, dims, tail),
        _ => return eval_array(s, &head, args).map(Next::Done),
    };
    let Some(shape_big) = parse_array_dimensions(dims) else {
        return eval_array(s, &head, args).map(Next::Done);
    };
    let Some(origins) = parse_array_origins(tail.first(), shape_big.len()) else {
        return eval_array(s, &head, args).map(Next::Done);
    };
    let total = checked_generated_shape_counts(s, &shape_big)?;
    let Some(shape) = shape_big.iter().map(bigint_count_to_usize).collect() else {
        return eval_array(s, &head, args).map(Next::Done);
    };
    Ok(collect(ArrayEvalState {
        operator: operator.clone(),
        output_head: tail.get(1).cloned().unwrap_or_else(|| system_expr("List")),
        shape,
        origins,
        total,
    }))
}

fn outer(s: &mut Session, args: &SharedArgs) -> library::Result {
    let Some((operator, rest)) = args.split_first() else {
        return eval_outer(s, &system_expr("Outer"), args).map(Next::Done);
    };
    let (inputs, level) = parse_outer_inputs_and_level(rest);
    if inputs.len() < 2 {
        return eval_outer(s, &system_expr("Outer"), args).map(Next::Done);
    }
    let output_head = outer_top_head(&inputs[0]);
    let mut input_shapes = Vec::with_capacity(inputs.len());
    let mut input_values = Vec::with_capacity(inputs.len());
    for (offset, input) in inputs.iter().enumerate() {
        match parse_outer_input(input, output_head.as_ref(), level) {
            Ok(parsed) => {
                input_shapes.push(parsed.shape);
                input_values.push(parsed.values);
            }
            Err(mismatch) => {
                return Ok(Next::Done(invalid_outer_heads_call(
                    s,
                    args,
                    mismatch,
                    offset + 2,
                )));
            }
        }
    }
    let output_shape: Vec<_> = input_shapes.iter().flatten().copied().collect();
    let shape_big = output_shape
        .iter()
        .copied()
        .map(BigInt::from)
        .collect::<Vec<_>>();
    let total = checked_generated_shape_counts(s, &shape_big)?;
    Ok(collect(OuterEvalState {
        operator: operator.clone(),
        output_head: output_head.unwrap_or_else(|| system_expr("List")),
        input_shapes,
        input_values,
        output_shape,
        total,
    }))
}

impl Plan for ArrayEvalState {
    fn call(&self, index: usize) -> Option<Expr> {
        (index < self.total).then(|| {
            Expr::call(
                self.operator.clone(),
                array_index_args(&self.shape, &self.origins, index),
            )
        })
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        Ok(Next::Done(rebuild_tensor_expr(
            &self.output_head,
            &self.shape,
            &answers,
        )))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.shape.capacity(), size_of::<usize>());
        v.visit_vm_capacity(self.origins.capacity(), size_of::<Expr>());
    }
}
impl Plan for OuterEvalState {
    fn call(&self, index: usize) -> Option<Expr> {
        (index < self.total)
            .then(|| Expr::call(self.operator.clone(), outer_call_args(self, index)))
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        Ok(Next::Done(rebuild_tensor_expr(
            &self.output_head,
            &self.output_shape,
            &answers,
        )))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.input_values.capacity(), size_of::<Vec<Expr>>());
        v.visit_vm_capacity(self.input_shapes.capacity(), size_of::<Vec<usize>>());
        v.visit_vm_capacity(
            self.input_values.iter().map(Vec::capacity).sum(),
            size_of::<Expr>(),
        );
        v.visit_vm_capacity(
            self.output_shape.capacity()
                + self.input_shapes.iter().map(Vec::capacity).sum::<usize>(),
            size_of::<usize>(),
        );
    }
}
