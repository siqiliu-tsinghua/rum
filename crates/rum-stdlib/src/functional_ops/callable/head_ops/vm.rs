use super::*;

/// Transfer the entire result expression. Only the non-evaluating operator
/// and diagnostic forms use the local handler.
pub(crate) fn vm_head_call(
    s: &mut Session,
    name: Symbol,
    args: SharedArgs,
) -> rum_runtime::kernel_api::vm_reconstruct::library::Result {
    use rum_runtime::kernel_api::vm_reconstruct::library::Next;
    let head = system_expr(name.name());
    if name.is_system_name("Through") {
        if let [expr] | [expr, _] = args.as_ref() {
            return Ok(Next::Tail(through_expression(expr, args.get(1))));
        }
        return eval_through(s, &head, &args).map(Next::Done);
    }
    let level = match args.as_ref() {
        [_, expr] if expr_as_non_negative_usize(expr).is_none() => Some(1),
        [_, _, level] => expr_as_non_negative_usize(level),
        _ => None,
    };
    if let Some(level) = level {
        return Ok(Next::Tail(operate_on_head_level(&args[1], &args[0], level)));
    }
    eval_operate(s, &head, &args).map(Next::Done)
}
