//! The private MatchQ interval has no guest calls between issue and Boolean delivery.
use super::*;
use crate::runtime::vm::{
    bytecode::Program,
    resources::{poll_guest, poll_interrupt},
};
use rum_core::IntValue;

pub(super) fn unobserved(s: &Session, program: &Program) -> bool {
    !program.scalar_observed(s)
        && s.engine.debugger_unobserved()
        && !profiling::lexical_profile_enabled()
        && !Session::snapshot_cache_profile_enabled()
        && !profiling::vm_builtin_timing_enabled()
        && !profiling::vm_definition_timing_enabled()
        && !profiling::vm_rhs_timing_enabled()
}

pub(super) fn stack_limits(s: &Session) -> (usize, usize) {
    (
        s.resource_limits.recursion_limit,
        s.resource_limits.native_stack_limit,
    )
}

// Only immediately after an unobserved check on this turn. Until the
// adjacent Eval or empty-work return there is no guest call, frame/PC
// change or new stack charge. Keep its poll, including output deferral.
pub(super) fn join_next(s: &Session) -> Result<bool, EvalError> {
    if !s.monitor_scopes.is_empty() || rum_core::repr_profile_enabled() {
        return Ok(false);
    }
    #[cfg(test)]
    if crate::runtime::vm::machine::probe::observing_turns() {
        return Ok(false);
    }
    #[cfg(any(test, feature = "test-continuation-slots"))]
    if !s.engine.debug.observers.is_empty() {
        return Ok(false);
    }
    poll_guest(s)?;
    Ok(true)
}

pub(super) fn issue_operand(
    s: &Session,
    work: &mut Vec<Work>,
    expr: Expr,
) -> Result<Step, EvalError> {
    match join_next(s) {
        Ok(true) => Ok(Step::Evaluate(expr)),
        pending => {
            // A stop at the poll still owns the unissued operand.
            work.push(Work::Eval(expr));
            pending?;
            Ok(Step::Continue)
        }
    }
}

fn small_integers(args: &[Expr]) -> bool {
    #[cfg(test)]
    probe::exact::scan();
    args.iter()
        .all(|a| matches!(a, Expr::Atom(Atom::Integer(IntValue::Small(_)))))
}

pub(super) fn raw(s: &Session, program: &Program, pattern: &Expr) -> bool {
    matches!(pattern, Expr::Call {head, args} if expr_as_symbol(head).is_some_and(|h| !h.is_system())
        && unobserved(s, program) && small_integers(args))
}

pub(super) fn plain_head(s: &Session, head: &Expr) -> bool {
    expr_as_symbol(head).is_some_and(|name| {
        !name.is_system()
            && s.attribute_set_for_symbol(name).is_empty()
            && s.definitions.get(name).is_none_or(|d| d.is_empty())
            && !s.dynamic_own_values.iter().any(|f| f.symbol == *name)
            && s.builtin_dispatch_spec_for_symbol(name).is_none()
    })
}

pub(super) fn prepared(s: &Session, program: &Program, pattern: &Expr, value: &Expr) -> bool {
    // The head and all children are atoms. The sole call has no attributes,
    // so pattern normalization is identity. Subject normalization still runs.
    matches!((pattern, value), (Expr::Call {head, args}, Expr::Call {head: other, args: parts})
        if args.len() == parts.len() && unobserved(s, program)
            && plain_head(s, head) && expr_as_symbol(head) == expr_as_symbol(other)
            && small_integers(args))
}

pub(super) fn plain_call_atom_args(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { args, .. } if args.iter().all(|arg| matches!(arg, Expr::Atom(_))))
}

#[inline]
fn exact_atom_equal(left: &Expr, right: &Expr) -> bool {
    match (left, right) {
        (
            Expr::Atom(Atom::Integer(IntValue::Small(left))),
            Expr::Atom(Atom::Integer(IntValue::Small(right))),
        ) => left == right,
        (Expr::Atom(Atom::Symbol(left)), Expr::Atom(Atom::Symbol(right))) => left == right,
        _ => left == right,
    }
}

pub(super) fn checked_equal(s: &Session, pattern: &Expr, value: &Expr) -> Result<bool, EvalError> {
    let (
        Expr::Call { head, args },
        Expr::Call {
            head: other,
            args: parts,
        },
    ) = (pattern, value)
    else {
        return Err(error("invalid prepared exact call"));
    };
    // The enclosing turn issued the Call. The ordinary matcher next checks
    // the head and every queued child, even after an early mismatch.
    poll_interrupt(s)?;
    let mut matched = match (head.as_ref(), other.as_ref()) {
        (Expr::Atom(Atom::Symbol(left)), Expr::Atom(Atom::Symbol(right))) => left == right,
        _ => head == other,
    };
    for (arg, part) in args.iter().zip(parts.iter()) {
        poll_interrupt(s)?;
        if matched {
            matched = exact_atom_equal(arg, part);
        }
    }
    Ok(matched)
}

#[cfg(test)]
mod turns;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_prepared_children_are_checked_independently_of_the_raw_bit() {
        let mut s = Session::new_suspension_vm();
        let pattern = s.lower_text("g[_Integer]").unwrap();
        let subject = s.lower_text("g[1]").unwrap();
        let mut cursor = Reconstruction::with_work(Work::MatchPrepared(true), 0);
        let mut values = vec![subject, pattern];
        let program = Program::default();
        let (_, log) = probe::exact::observe(None, None, || {
            while !cursor.work.is_empty() {
                cursor.advance(&mut s, &mut values, &program).unwrap();
            }
        });
        assert_eq!(values, [system_expr("True")]);
        assert_eq!(log.admissions, 0);
    }

    #[test]
    fn prepared_heads_require_the_same_symbol_including_identity() {
        let s = Session::new_suspension_vm();
        let program = Program::default();
        let fresh = |id| Expr::Atom(Atom::Symbol(Symbol::with_identity("Global`", "g", id)));
        let call = |head| Expr::call(head, vec![Expr::small_integer(3)]);
        let pattern = call(fresh(1));
        assert!(prepared(&s, &program, &pattern, &call(fresh(1))));
        for head in [
            fresh(2),
            Expr::symbol("g"),
            Expr::contextual_symbol("Other`", "g"),
            call(fresh(1)),
        ] {
            assert!(!prepared(&s, &program, &pattern, &call(head)));
        }
    }

    #[test]
    fn array_rank_never_carries_raw_exact_syntax() {
        let mut s = Session::new_suspension_vm();
        s.install_vm_array_plan(|_, _| Some((1, vec![])));
        let p = s.lower_text("g[1]").unwrap();
        let mut cursor = Reconstruction::new(
            Symbol::system("ArrayQ"),
            vec![Expr::small_integer(3), p].into(),
            0,
        );
        cursor
            .advance(&mut s, &mut Vec::new(), &Program::default())
            .unwrap();
        assert!(matches!(
            cursor.work.as_slice(),
            [
                Work::ArrayLeaves(..),
                Work::MatchPrepared(false),
                Work::Prepare(_)
            ]
        ));
    }

    #[test]
    fn near_deadlines_decline_before_the_first_raw_argument() {
        use std::time::{Duration, Instant};
        let mut s = Session::new_suspension_vm();
        let pattern = Expr::call(Expr::symbol("g"), vec![Expr::small_integer(1); 100_000]);
        for host in [false, true] {
            let deadline = Some(Instant::now() + Duration::from_micros(1));
            if host {
                s.eval_deadline = deadline;
            } else {
                s.current_time_deadline = deadline;
            }
            let (eligible, counts) =
                probe::exact::observe(None, None, || raw(&s, &Program::default(), &pattern));
            assert!(!eligible);
            assert_eq!(counts.scans, 0);
            s.current_time_deadline = None;
        }
    }
    #[test]
    fn live_attributes_dynamic_binding_and_observers_decline() {
        let expr = Expr::call(Expr::symbol("g"), vec![Expr::small_integer(3)]);
        let name = Symbol::from_name("g");
        for attr in [
            Attribute::Flat,
            Attribute::Orderless,
            Attribute::OneIdentity,
        ] {
            let mut s = Session::new_suspension_vm();
            s.set_attribute_set_for_symbol(name, AttributeSet::from_attribute(attr));
            assert!(!prepared(&s, &Program::default(), &expr, &expr));
        }
        let mut s = Session::new_suspension_vm();
        s.push_dynamic_own_value_binding(name, None);
        assert!(!prepared(&s, &Program::default(), &expr, &expr));
        for which in [
            "program trace",
            "program profile",
            "monitor",
            "queued pause",
            "stepping",
            "paused",
        ] {
            let mut s = Session::new_suspension_vm();
            let mut p = Program::default();
            match which {
                "program trace" => p.tracing = true,
                "program profile" => p.profile = Some(Box::default()),
                "monitor" => {
                    s.monitor_callbacks_enabled = true;
                    s.monitor_scopes.push(MonitorScope {
                        display_expr: expr.clone(),
                        evaluation_monitor: None,
                        step_monitor: None,
                        last_display: None,
                    });
                }
                "queued pause" => s.vm_pause_handle().unwrap().request_pause(),
                "stepping" => s.engine.resume_step(true),
                _ => s.engine.parked(false),
            }
            let (_, counts) = probe::exact::observe(None, None, || {
                assert!(!raw(&s, &p, &expr), "{which}");
                assert!(!prepared(&s, &p, &expr, &expr), "{which}");
            });
            assert_eq!(counts.scans, 0, "{which}");
        }
    }
}
