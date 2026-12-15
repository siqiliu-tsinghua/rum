use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::cell::RefCell;

#[test]
fn stack_verdict_expires_on_a_callee_frame_push() {
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    s.eval_request("h[x_]:=(1;2;71); g[x_]:=h[x]; f[x_]:=g[x]")
        .unwrap();
    let mut m = machine(&mut s, "f[0]");
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(71));
    let mut m = machine(&mut s, "f[0]");
    s.set_recursion_limit(2);
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::RecursionLimitExceeded { limit: 2 })
    ));
}

#[test]
fn jump_into_an_inline_operand_rechecks_last_pc_before_leaving_the_range() {
    use crate::runtime::vm::guest::Op;
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let mut m = machine(&mut s, "f[g[1]]");
    let block = &mut m.program.blocks[m.program.entry];
    // Jump into an indexed operand, then attempt to leave it immediately.
    let prepare = block
        .iter()
        .position(|op| matches!(op, Instruction::Guest(Op::PrepareArguments(..))))
        .unwrap();
    let after = block.len();
    block[0] = Instruction::Jump(prepare + 1);
    block[prepare + 1] = Instruction::Push(Expr::small_integer(71));
    block[prepare + 2] = Instruction::Jump(after);
    block.extend([
        Instruction::Discard,
        Instruction::Push(Expr::small_integer(72)),
    ]);
    // A late poll at the completion can report the same limit after the
    // exit jump. Require the depth check to stop before that jump issues.
    thread_local! { static ISSUED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) }; }
    let _probe = Probe::install(|_, pc, _, _| ISSUED.with_borrow_mut(|pcs| pcs.push(pc)));
    s.set_recursion_limit(1);
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::RecursionLimitExceeded { limit: 1 })
    ));
    assert_eq!(ISSUED.take(), [0, prepare + 1]);
}

#[test]
fn zero_time_scope_reclassifies_before_the_first_body_effect() {
    let mut s = vm_session();
    let done = s
        .eval_request(r#"1;2;TimeConstrained[(3;4;Print["expired"];5),0,73]"#)
        .unwrap();
    assert_eq!(done.value, Expr::small_integer(73));
    assert!(done.prints.is_empty());
    assert!(s.current_time_deadline.is_none());
}

#[test]
fn armed_guest_deadline_expires_before_the_next_inner_instruction() {
    thread_local! { static FIRED: Cell<bool> = const { Cell::new(false) }; }
    let mut s = vm_session();
    let _probe = Probe::install(|s, pc, _, _| {
        if pc == 1 && s.current_time_deadline.is_some() && !FIRED.replace(true) {
            s.current_time_deadline = Some(Instant::now());
        }
    });
    let done = s
        .eval_request(r#"TimeConstrained[(1;2;Print["late"];3),3600,74]"#)
        .unwrap();
    assert!(FIRED.take());
    assert_eq!(done.value, Expr::small_integer(74));
    assert!(
        done.prints.is_empty(),
        "cold effect ran past guest deadline"
    );
}

#[test]
fn peak_in_spare_operand_capacity_before_discard_takes_the_memory_fallback() {
    thread_local! { static CHARGES: Cell<(usize, usize)> = const { Cell::new((0,0)) }; }
    let _entry = NativeStackEntry::enter();
    let payload = "x".repeat(32000);
    let run = |limit: usize, calibrate: bool| {
        let mut s = vm_session();
        let mut m = machine(
            &mut s,
            &format!(r#"MemoryConstrained[(0;"{payload}";7),{limit},81]"#),
        );
        m.values.reserve(8);
        let capacity = m.values.capacity();
        // Keep the calibration per-instruction independently of the memory guard.
        let probe = calibrate.then(|| {
            s.current_time_deadline = Some(Instant::now() + std::time::Duration::from_secs(3600));
            Probe::install(|s, pc, _, _| {
                if s.current_memory_limit.is_some() {
                    let (before, peak) = CHARGES.get();
                    // The active charge describes the beginning of this turn.
                    match pc {
                        3 => CHARGES.set((s.current_memory_proxy_bytes_for_test(), peak)),
                        4 => CHARGES.set((before, s.current_memory_proxy_bytes_for_test())),
                        _ => (),
                    }
                }
            })
        });
        let value = m.run_until_input(&mut s).unwrap();
        drop(probe);
        assert_eq!(m.values.capacity(), capacity);
        assert!(s.current_memory_limit.is_none());
        assert_eq!(s.engine.active_bytes(), 0);
        value
    };
    assert_eq!(run(1_000_000_000, true), Expr::small_integer(7));
    let (before, peak) = CHARGES.take();
    assert!(
        before > 0 && peak >= before + payload.len(),
        "before={before}, peak={peak}"
    );
    assert_eq!(
        run(before + payload.len() / 2, false),
        Expr::small_integer(81)
    );
}

#[test]
fn child_retirement_then_second_cancel_preserves_caller_and_releases_both_owners() {
    thread_local! {
        static CLEANUPS: RefCell<Vec<(String, Expr)>> = const { RefCell::new(Vec::new()) };
        static AGAIN: Cell<bool> = const { Cell::new(false) };
        static LIVE: Cell<usize> = const { Cell::new(0) };
    }
    let source = r#"Block[{x=12}, WithCleanup[WithCleanup[WithCleanup[
        (1;2;Print[ValueQ[WithCleanup[(x=99;InputString["trial"]),Echo["trial",x]]]];
         Echo["arm",x];Echo["live",x];InputString[x]),
        Echo["inner",x]],Echo["middle",x]],Echo["outer",x]]]"#;
    let mut charges = Vec::new();
    for (checked, again) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut s = vm_session();
        test_builtins::register_test_control_builtins(&mut s);
        s.register_vm_test_callback(BuiltinSpec::ordinary(
            "Echo",
            "",
            |s, _, args| {
                let [Expr::Atom(Atom::String(tag)), value] = args.as_ref() else {
                    panic!("invalid probe")
                };
                if tag == "arm" {
                    s.current_memory_limit = Some(usize::MAX);
                    s.note_accounting_arm();
                } else if tag == "live" {
                    assert_eq!(*value, Expr::small_integer(12));
                    s.assert_maintained_memory_accounting();
                    LIVE.set(s.engine.active_bytes());
                } else {
                    assert!(s.abandonment_active);
                    CLEANUPS.with_borrow_mut(|log| log.push((tag.clone(), value.clone())));
                    if tag == "middle" && AGAIN.get() {
                        s.request_cancel_handle().cancel();
                    }
                }
                Ok(system_expr("Null"))
            },
            MemoryGrowthContract::NonAmplifying,
        ));
        s.eval_request("x=41").unwrap();
        if checked {
            s.current_time_deadline = Some(Instant::now() + std::time::Duration::from_secs(3600));
        }
        let handle = s.request_cancel_handle();
        AGAIN.set(again);
        let wait = s.eval_request(source).unwrap_err();
        assert_eq!(
            wait.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("12")
            }
        );
        assert_eq!(wait.prints, ["True"]);
        let live = LIVE.take();
        let parked = s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension);
        assert!(live > size_of::<Machine>() && parked > size_of::<Machine>());
        charges.push((live, parked));
        assert_eq!(s.engine.active_bytes(), 0);
        s.assert_maintained_memory_accounting();
        handle.cancel();
        let done = s
            .finish_cancelled_pending_evaluation_request()
            .unwrap()
            .unwrap();
        assert_eq!(done.termination, Some(EvalTerminationReason::Cancelled));
        let log = CLEANUPS.take();
        let tags: Vec<_> = log.iter().map(|(s, _)| s.as_str()).collect();
        let expected = ["trial", "inner", "middle", "outer"];
        assert_eq!(tags, expected[..if again { 3 } else { 4 }]);
        assert_eq!(log[0].1, Expr::small_integer(99));
        for (_, binding) in &log[1..] {
            assert_eq!(*binding, Expr::small_integer(12));
        }
        let skipped = done
            .messages
            .iter()
            .filter(|msg| msg.symbol == "WithCleanup" && msg.tag == "skipped")
            .collect::<Vec<_>>();
        assert_eq!(skipped.len(), usize::from(again));
        if again {
            assert!(skipped[0].text.ends_with("1."));
        }
        assert_eq!(s.engine.active_bytes(), 0);
        for owner in [
            MemoryOwner::PendingSuspension,
            MemoryOwner::ResumingSuspension,
        ] {
            assert_eq!(s.walked_memory_owner_bytes(owner), 0);
        }
        s.assert_maintained_memory_accounting();
        assert_eq!(s.eval_request("x").unwrap().value, Expr::small_integer(41));
    }
    assert!(
        charges.windows(2).all(|pair| pair[0] == pair[1]),
        "live/parked {charges:?}"
    );
}
