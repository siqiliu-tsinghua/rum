//! Local guest operations dispatched by the stdlib cursor driver.
//! Unrecognized names are rejected here before any handler runs.
use rum_core::{SharedArgs, Symbol};
use rum_runtime::kernel_api::{EvalError, Session, vm_reconstruct::library};

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    match name.name() {
        "Lookup" => crate::associations::basic::lookup::vm::start(s, args),
        "DeleteMissing" => crate::associations::delete_missing(s, args),
        "Mean" | "Median" => crate::arithmetic::vm_average(s, name, args),
        "Comap" | "ComapApply" => crate::functional_ops::vm_comap(s, name, args),
        "Through" | "Operate" => crate::functional_ops::vm_head_call(s, name, args),
        "Scan" => crate::functional_ops::vm_scan(s, args),
        _ => Err(EvalError::VmError(format!(
            "unsupported stdlib cursor for {name}"
        ))),
    }
}
