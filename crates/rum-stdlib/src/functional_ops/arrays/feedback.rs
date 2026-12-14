use super::*;

pub(crate) fn feedback_tensor(expr: &Expr, head: &Expr) -> Option<(Vec<usize>, Vec<Expr>)> {
    let node = parse_tensor_node(expr, head);
    Some((tensor_shape(&node)?, flatten_tensor_scalars(&node)))
}

pub(crate) fn feedback_tensor_result(head: &Expr, shape: &[usize], flat: &[Expr]) -> Expr {
    rebuild_tensor_expr(head, shape, flat)
}
