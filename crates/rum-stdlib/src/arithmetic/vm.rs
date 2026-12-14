use super::*;

/// The nonempty mean and even median issue arithmetic on the VM. Other
/// shapes only validate, return a residual, or select the middle element.
pub(crate) fn vm_average(
    s: &mut Session,
    name: rum_core::Symbol,
    args: SharedArgs,
) -> rum_runtime::kernel_api::vm_reconstruct::library::Result {
    use rum_runtime::kernel_api::vm_reconstruct::library::Next;
    let head = system_expr(name.name());
    let items = match args.as_ref() {
        [list] => call_items_with_head(list, &system_expr("List")),
        _ => None,
    };
    let mean = name.is_system_name("Mean");
    if let Some(items) = items.filter(|xs| !xs.is_empty() && (mean || xs.len() % 2 == 0)) {
        let (sum, divisor) = if mean {
            (
                Expr::call(system_expr("Total"), vec![args[0].clone()]),
                items.len(),
            )
        } else {
            let mut sorted = items.to_vec();
            sorted.sort_by(rum_runtime::kernel_api::compare_expr_canonical);
            let mid = sorted.len() / 2;
            (
                Expr::call(system_expr("Plus"), sorted[mid - 1..=mid].to_vec()),
                2,
            )
        };
        return Ok(Next::Tail(Expr::call(
            system_expr("Divide"),
            vec![sum, Expr::integer(BigInt::from(divisor))],
        )));
    }
    if mean {
        eval_mean(s, &head, &args)
    } else {
        stats::eval_median(s, &head, &args)
    }
    .map(Next::Done)
}
