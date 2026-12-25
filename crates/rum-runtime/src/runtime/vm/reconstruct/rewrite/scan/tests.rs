use super::*;
use crate::runtime::debug_tools::resources::vm_payload_bytes;
use crate::runtime::vm::machine::Machine;
use std::cell::Cell;

thread_local! {
    pub(super) static KEY_READS: Cell<usize> = const { Cell::new(0) };
}

// Rules n+1 .. 2n. The root and head miss. The argument hits the last rule.
fn pending(s: &mut Session, n: usize, hit: bool) -> Reconstruction {
    let target = Expr::call(
        system_expr("List"),
        vec![Expr::small_integer((2 * n) as i64)],
    );
    let mut c = scan_work::cursor(&target, n);
    let mut values = Vec::new();
    loop {
        if let Some(Work::Rewrite(Task::Scan(e, _, 0))) = c.work.last() {
            if !hit || matches!(e, Expr::Atom(Atom::Integer(_))) {
                assert!(values.is_empty());
                assert!(
                    matches!(&c.rewrite.as_ref().unwrap().plan, Plan::Indexed(keys) if keys.len() == n)
                );
                return c;
            }
        }
        match c.advance(s, &mut values, &Program::default()).unwrap() {
            Step::Continue => (),
            Step::Evaluate(e) => values.push(e),
            Step::Return(_) => panic!("missing unissued scan"),
        }
    }
}

#[test]
fn lookup_reads_logarithmically_many_rule_keys() {
    let s = &mut Session::new_suspension_vm();
    for n in [32usize, 64, 512, 1024] {
        let mut c = pending(s, n, false);
        let r = c.rewrite.as_mut().unwrap();
        for target in [n, n + 1, n + n / 2, 2 * n, 2 * n + 1] {
            KEY_READS.take();
            let found = r
                .first_rule(s, &Program::default(), &Expr::small_integer(target as i64))
                .unwrap();
            let reads = KEY_READS.take();
            let expected = (0..n).find(|i| i + n + 1 == target).unwrap_or(n);
            assert_eq!(found, expected);
            assert!(
                (1..=n.ilog2() as usize + 2).contains(&reads),
                "{n}/{target}: {reads}"
            );
        }
    }
}

#[test]
fn key_equality_distinguishes_numeric_representations_and_symbol_identities() {
    let atoms = [
        Atom::Integer(IntValue::Small(1)),
        Atom::Integer(IntValue::Big(Box::new(BigInt::from(1)))),
        Atom::Rational(Box::new(rum_core::Rational::one())),
        Atom::String("a".into()),
        Atom::Symbol(Symbol::new("Global`", "a")),
        Atom::Symbol(Symbol::with_identity("Global`", "a", 1)),
        Atom::Symbol(Symbol::with_identity("Global`", "a", 2)),
        Atom::Symbol(Symbol::new("Other`", "a")),
    ];
    for a in &atoms {
        for b in &atoms {
            assert_eq!(key(a).cmp(&key(b)).is_eq(), a == b);
        }
    }
}

fn bytes(c: &Reconstruction) -> usize {
    vm_payload_bytes(|v| {
        c.trace_roots(v);
        c.visit_capacity(v);
    })
}

#[test]
fn a_live_index_charges_only_source_offsets_and_retires_before_result_evaluation() {
    let mut s = Session::new_suspension_vm();
    let n = 37;
    let mut c = pending(&mut s, n, false);
    let active = bytes(&c);
    let index = std::mem::replace(&mut c.rewrite.as_mut().unwrap().plan, Plan::Linear);
    assert_eq!(active - bytes(&c), n * size_of::<usize>());
    c.rewrite.as_mut().unwrap().plan = index;
    let mut values = Vec::new();
    loop {
        match c.advance(&mut s, &mut values, &Program::default()).unwrap() {
            Step::Continue => (),
            Step::Evaluate(result) => {
                assert_eq!(result, s.lower_text("{0}").unwrap());
                assert!(matches!(c.rewrite.as_ref().unwrap().plan, Plan::Linear));
                break;
            }
            Step::Return(_) => panic!("missing result evaluation"),
        }
    }
}

#[test]
fn a_late_observer_disables_the_index_before_skipping_a_turn() {
    for mode in [
        "profile",
        "trace",
        "debugger",
        "meter",
        "time",
        "lexical",
        "pass limit",
        "monitor",
    ] {
        let mut s = Session::new_suspension_vm();
        let mut c = pending(&mut s, 32, false);
        let mut p = Program::default();
        let _profile = (mode == "lexical").then(profiling::tests::engine_support::enabled);
        match mode {
            "profile" => p.profile = Some(Box::default()),
            "trace" => s.enable_tracing(true),
            "debugger" => drop(s.vm_pause_handle().unwrap()),
            "meter" => s.current_memory_limit = Some(usize::MAX),
            "time" => s.current_time_deadline = Some(std::time::Instant::now()),
            "pass limit" => s.set_evaluation_pass_limit(1),
            "monitor" => {
                s.monitor_callbacks_enabled = false;
                s.monitor_scopes.push(MonitorScope {
                    display_expr: system_expr("Null"),
                    evaluation_monitor: None,
                    step_monitor: None,
                    last_display: None,
                });
            }
            _ => (),
        }
        c.advance(&mut s, &mut vec![], &p).unwrap();
        assert!(
            matches!(c.work.last(), Some(Work::Rewrite(Task::Scan(_, 0, 1)))),
            "{mode}"
        );
        assert!(matches!(c.rewrite.as_ref().unwrap().plan, Plan::Linear));
    }
}

#[test]
fn every_skipped_rejection_polls_and_cancellation_keeps_the_next_unissued_scan() {
    // Start with a real accepted cancellation in the synchronous output
    // interval. Spend the last 'remaining' deferred polls inside Scan(0).
    for hit in [false, true] {
        let skipped = if hit { 31 } else { 32 };
        for remaining in 0..=skipped {
            let mut s = Session::new_suspension_vm();
            let ticket = s.request_cancel_handle();
            s.activate_pending_accepted_request().unwrap();
            s.begin_top_level_interrupt_budget();
            let mut c = pending(&mut s, 32, hit);
            let before = bytes(&c);
            let segment = s.engine.enter_segment(false);
            ticket.cancel();
            s.engine.output_cancelled();
            for _ in remaining..Machine::MAX_SIMPLE_RUN {
                assert!(s.engine.within_output_interval());
            }
            let result = c.advance(&mut s, &mut vec![], &Program::default());
            assert!(!s.engine.within_output_interval());
            s.engine.leave_segment(segment);
            if remaining == skipped {
                assert!(matches!(result, Ok(Step::Continue)));
                assert!(matches!(c.work.last(), Some(Work::Match(_))) == hit);
            } else {
                assert!(matches!(result, Err(EvalError::Cancelled)));
                assert!(
                    matches!(c.work.last(), Some(Work::Rewrite(Task::Scan(_, level, i)))
                    if *level == usize::from(hit) && *i == remaining + 1)
                );
                assert_eq!(before - bytes(&c), 32 * size_of::<usize>());
            }
        }
    }
}

#[test]
fn replace_at_pending_positions_charge_outer_and_inner_capacity() {
    let mut s = Session::new_suspension_vm();
    let Expr::Call { args, .. } = s
        .lower_text("ReplaceAt[<|a->{1,2},b:>{3,4}|>,2->9,{System`All,-1}]")
        .unwrap()
    else {
        panic!("expected call")
    };
    let mut c = Reconstruction::new(Symbol::system("ReplaceAt"), args, 0);
    let mut values = Vec::new();
    while !matches!(c.work.last(), Some(Work::Rewrite(Task::Scan(..)))) {
        match c.advance(&mut s, &mut values, &Program::default()).unwrap() {
            Step::Continue => (),
            Step::Evaluate(e) => values.push(e),
            Step::Return(_) => panic!("missing ReplaceAt scan"),
        }
    }
    let active = bytes(&c);
    let Plan::Positions(paths) = &mut c.rewrite.as_mut().unwrap().plan else {
        panic!("missing positions");
    };
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| p.len() == 2));
    let more = paths[1].capacity() - paths[1].len() + 20;
    paths[1].reserve_exact(more);
    let expanded = bytes(&c);
    assert_eq!(
        expanded - active,
        20 * size_of::<isize>(),
        "pending path capacity"
    );
    let Plan::Positions(paths) = &mut c.rewrite.as_mut().unwrap().plan else {
        panic!("missing positions");
    };
    paths.reserve_exact(paths.capacity() - paths.len() + 10);
    assert_eq!(
        bytes(&c) - expanded,
        10 * size_of::<Vec<isize>>(),
        "pending positions capacity"
    );
}
