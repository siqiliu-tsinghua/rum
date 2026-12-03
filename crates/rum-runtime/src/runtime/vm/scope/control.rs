use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::kernel_data::control_data::finish_with_cleanup_outcomes;

pub(super) fn start(
    s: &mut Session,
    name: Symbol,
    args: SharedArgs,
    handler: BuiltinFn,
) -> Result<Next, EvalError> {
    let n = name.name();
    match (n, args.as_ref()) {
        ("WithCleanup", [body, cleanup]) => Ok(Next::Eval(
            body.clone(),
            Phase::CleanupPrimary(cleanup.clone()),
        )),
        ("WithCleanup", [init, body, cleanup]) => Ok(Next::Eval(
            init.clone(),
            Phase::CleanupInit(body.clone(), cleanup.clone()),
        )),
        ("AbortProtect", [body]) => {
            let checkpoint = s.abort_protect_pending;
            s.abort_protect_depth += 1;
            Ok(Next::Eval(body.clone(), Phase::AbortProtect(checkpoint)))
        }
        ("BlockRandom", [body]) => Ok(Next::Eval(body.clone(), Phase::Random(s.prng_state))),
        ("Dialog", _) => s.vm_dialog_body(&args).map_or_else(
            |v| Ok(Next::Return(v)),
            |body| Ok(Next::Eval(body, Phase::Dialog)),
        ),
        ("Once", _) => s.vm_once(&args),
        ("Message", [target, ..]) => s.vm_message(target, &args),
        ("SetOptions", [_, _, ..]) => s.vm_set_options(&args),
        ("Names", [pattern]) if expr_as_string(pattern).is_some() => {
            s.vm_names(&args).map(Next::Return)
        }
        ("SetAttributes" | "ClearAttributes", _) => s.vm_update_attributes(name, args),
        ("Evaluate", [body]) => Ok(Next::Eval(body.clone(), Phase::Tail)),
        ("ReleaseHold", [body]) => Ok(Next::Eval(
            release_hold_once(body).unwrap_or_else(|| body.clone()),
            Phase::Tail,
        )),
        // These native handlers either validate the call or construct its result.
        // FinishCall evaluates any generated callback on the current machine.
        (
            "Evaluate" | "ReleaseHold" | "Map" | "MapIndexed" | "MapAll" | "MapThread" | "KeyMap"
            | "KeyValueMap" | "Values" | "Attributes" | "Failure",
            _,
        ) => s
            .run_builtin_handler(handler, &system_expr(n), &args)
            .map(Next::Return),
        (
            "Blank" | "PatternTest" | "Pattern" | "Condition" | "Exception" | "OptionsPattern"
            | "Hold" | "HoldComplete",
            _,
        ) => Ok(Next::Return(Expr::call_with_shared_args(
            system_expr(n),
            args,
        ))),
        (
            "Break" | "Continue" | "Exit" | "Begin" | "TestCreate" | "Abort" | "Return"
            | "MessageName" | "Unprotect" | "FailureQ" | "ThrowException" | "SeedRandom"
            | "RandomInteger" | "Pause" | "DeclarePackage" | "End" | "EndPackage",
            _,
        )
        | ("WithCleanup" | "BlockRandom" | "AbortProtect" | "Message" | "SetOptions", _) => s
            .run_builtin_handler(handler, &system_expr(n), &args)
            .map(Next::Return),
        _ => Err(error(&format!("unsupported VM scope {name}"))),
    }
}

pub(super) fn resume(s: &mut Session, phase: Phase, result: Outcome) -> Result<Next, EvalError> {
    match phase {
        Phase::CleanupInit(body, cleanup) => match result {
            Ok(_) => Ok(Next::Eval(body, Phase::CleanupPrimary(cleanup))),
            Err(e) => Ok(Next::Eval(cleanup, Phase::CleanupFinish(Err(e)))),
        },
        Phase::CleanupPrimary(cleanup) => Ok(Next::Eval(cleanup, Phase::CleanupFinish(result))),
        Phase::CleanupFinish(primary) => {
            finish_with_cleanup_outcomes(primary, result).map(Next::Return)
        }
        Phase::AbortProtect(mark) => s
            .resume_abort_protect_after_body(mark, result)
            .map(Next::Return),
        Phase::Random(saved) => {
            s.prng_state = saved;
            result.map(Next::Return)
        }
        Phase::Dialog => match result {
            Err(EvalError::Return { value }) => Ok(Next::Return(value)),
            other => other.map(Next::Return),
        },
        Phase::Once(key) => {
            let value = result?;
            s.once_values.insert(key, value.clone());
            s.refresh_memory_owner(MemoryOwner::OnceValues);
            Ok(Next::Return(value))
        }
        Phase::SetOptions(targets, list, args) => s
            .finish_set_options_from_resolved(&targets, list, &args, result?)
            .map(Next::Return),
        Phase::UpdateAttributes(name, args, targets) => s
            .vm_finish_update_attributes(name, &args, &targets, result?)
            .map(Next::Return),
        _ => Err(error("invalid control scope return")),
    }
}
