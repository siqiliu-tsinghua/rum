//! Test-only armed companion for the restricted Extract pilot. The private
//! test installation registers it together with the catalog spec; every later
//! registration of the same name removes it. Pointer equality can only veto
//! the takeover: an arbitrary supplied handler always runs unchanged, and no
//! production installation exists (step 2 report).
use super::*;

// Same rationale as BuiltinSpec's derived equality: only catalog-origin
// function pointers are compared, and the result vetoes rather than grants.
#[allow(unpredictable_function_pointer_comparisons)]
pub(in crate::runtime) fn eval_accounted_extract(
    context: &mut AccountingContext<'_>,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    let session = &mut *context.session;
    // A genuinely admitted canonical invocation only: the companion is
    // reached through the armed split after the ordinary capability checks,
    // and the live route must still bind the kernel handler with its catalog
    // grant. Pointer equality never grants this choice.
    let canonical = expr_as_symbol(head).copied().is_some_and(|name| {
        session
            .builtin_dispatch_spec_for_symbol(&name)
            .is_some_and(|spec| {
                spec.handler == Some(Session::eval_extract as BuiltinFn)
                    && session.vm_catalog_builtin_is_canonical(name)
            })
    });
    if !canonical {
        return match expr_as_symbol(head)
            .and_then(|symbol| session.builtin_dispatch_spec_for_symbol(symbol))
            .and_then(|spec| spec.handler)
        {
            Some(handler) => handler(session, head, args),
            None => Err(EvalError::VmError(
                "armed extract dispatch lost its handler".to_owned(),
            )),
        };
    }
    session.eval_extract_positions::<true>(head, args)
}
