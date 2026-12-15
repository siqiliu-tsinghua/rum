use super::*;
use crate::runtime::debug_tools::{
    resources::{MemoryOwner, combine_time_deadlines, parse_time_constraint_duration},
    vm_duration,
};

pub(super) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> Result<Next, EvalError> {
    let n = name.name();
    match (n, args.as_ref()) {
        ("Timing" | "AbsoluteTiming" | "RepeatedTiming", [body]) => Ok(Next::Eval(
            body.clone(),
            Phase::Timing(
                body.clone(),
                if n == "RepeatedTiming" { 3 } else { 1 },
                Instant::now(),
                None,
            ),
        )),
        ("Timing" | "AbsoluteTiming" | "RepeatedTiming", _) => Ok(Next::Return(
            s.invalid_call_with_exact_arg_count(n, &args, 1),
        )),
        ("TimeConstrained" | "MemoryConstrained", [_, limit] | [_, limit, _]) => {
            Ok(Next::Eval(limit.clone(), Phase::Limit(name, args)))
        }
        ("TimeConstrained" | "MemoryConstrained", _) => {
            Ok(Next::Return(s.invalid_call_with_arg_range(n, &args, 2, 3)))
        }
        ("Quiet", [_, ..]) if args.len() <= 2 => message(s, name, &args, 1, None),
        ("Check", [_, fallback, ..]) if args.len() <= 3 => {
            message(s, name, &args, 2, Some(fallback.clone()))
        }
        ("Quiet" | "Check", _) => {
            let expected = if n == "Quiet" { "1 or 2" } else { "2 or 3" };
            Ok(Next::Return(s.invalid_call_with_message(
                n,
                &args,
                "argx",
                format!("expected {expected} argument(s), got {}", args.len()),
            )))
        }
        _ => Err(error("invalid observation scope")),
    }
}

fn message(
    s: &mut Session,
    name: Symbol,
    args: &[Expr],
    index: usize,
    fallback: Option<Expr>,
) -> Result<Next, EvalError> {
    match s.normalize_optional_message_selectors(args.get(index)) {
        Ok(selectors) => Ok(Next::Eval(
            args[0].clone(),
            Phase::Message(name, selectors, s.output_mark(), fallback.map(Box::new)),
        )),
        Err(e) => Ok(Next::Return(s.invalid_call_with_arg_form(
            name.name(),
            args,
            e.message(),
        ))),
    }
}

pub(super) fn resume(s: &mut Session, phase: Phase, result: Outcome) -> Result<Next, EvalError> {
    match phase {
        Phase::Timing(body, left, started, best) => {
            let value = result?;
            let elapsed = started.elapsed();
            let best = best.map_or(elapsed, |d| d.min(elapsed));
            if left > 1 {
                Ok(Next::Eval(
                    body.clone(),
                    Phase::Timing(body, left - 1, Instant::now(), Some(best)),
                ))
            } else {
                Ok(Next::Return(Expr::call(
                    system_expr("List"),
                    vec![vm_duration(best), value],
                )))
            }
        }
        Phase::Limit(name, args) => {
            let limit = result?;
            let fallback = args.get(2).cloned();
            let next = if name.is_system_name("TimeConstrained") {
                let Some(duration) = parse_time_constraint_duration(&limit) else {
                    return Ok(Next::Return(s.invalid_call_with_arg_form(name.name(),&args,"expected the timeout argument to be a non-negative exact number in the current first-pass subset")));
                };
                let prior = s.current_time_deadline;
                s.current_time_deadline = Some(combine_time_deadlines(prior, duration));
                Phase::Time(prior, fallback)
            } else {
                let Some(limit) = expr_as_non_negative_usize(&limit) else {
                    return Ok(Next::Return(s.invalid_call_with_arg_form(
                        name.name(),
                        &args,
                        "expected the memory limit argument to be a non-negative exact integer",
                    )));
                };
                let prior = s.current_memory_limit;
                s.current_memory_limit = Some(prior.map_or(limit, |p| p.min(limit)));
                s.note_accounting_arm();
                Phase::Memory(prior, fallback)
            };
            Ok(Next::Eval(args[0].clone(), next))
        }
        Phase::Time(prior, fallback) => {
            s.current_time_deadline = prior;
            if matches!(result, Err(EvalError::TimeConstraintExceeded)) {
                Ok(constraint_fallback(fallback))
            } else {
                result.map(Next::Return)
            }
        }
        Phase::Memory(prior, fallback) => {
            s.current_memory_limit = prior;
            if matches!(result, Err(EvalError::MemoryConstraintExceeded { .. })) {
                Ok(constraint_fallback(fallback))
            } else {
                result.map(Next::Return)
            }
        }
        Phase::Message(name, selectors, mark, fallback) => {
            if name.is_system_name("Quiet") {
                return s
                    .resume_quiet_after_primary(selectors.as_deref(), mark, result)
                    .map(Next::Return);
            }
            if let Err(e) = &result {
                s.emit_non_loader_eval_message(mark, e);
            }
            let matched = selectors.as_ref().map_or_else(
                || s.messages.has_after(mark),
                |sel| s.messages_since_match(mark, sel),
            );
            if result.is_ok() {
                s.handled_non_loader_eval_errors.truncate_after(mark);
                s.refresh_memory_owner(MemoryOwner::HandledNonLoaderEvalErrors);
            }
            if matched {
                return Ok(Next::Eval(
                    *fallback.ok_or_else(|| error("missing Check fallback"))?,
                    Phase::Tail,
                ));
            }
            result.map(Next::Return)
        }
        _ => Err(error("invalid observation return")),
    }
}
fn constraint_fallback(fallback: Option<Expr>) -> Next {
    fallback.map_or_else(
        || Next::Return(system_expr("$Aborted")),
        |e| Next::Eval(e, Phase::Tail),
    )
}
