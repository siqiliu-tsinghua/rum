use super::*;

#[test]
fn clearing_live_key_then_cancelling_restores_only_the_snapshot() {
    let run = |long| {
        let mut s = prepared(&format!("ClearAll[f];{BODY}"), long);
        let handle = s.request_cancel_handle();
        suspended(
            s.eval_request(r#"MemoryConstrained[Get["Key`"],100000000]"#),
            "one",
        );
        assert!(s.message_definitions.is_empty());
        let one = row(&s);
        suspended(s.resume_eval_request_with_input("ok"), "two");
        let two = row(&s);
        handle.cancel();
        let result = s.resume_eval_request_with_input("discarded").unwrap();
        assert_eq!(result.termination, Some(EvalTerminationReason::Cancelled));
        assert_eq!(RESTORES.with(Cell::get), 1);
        assert_eq!(
            s.inspect("f").unwrap().message_tags[0].len(),
            1 + usize::from(long) * EXTRA
        );
        idle(&mut s);
        [one, two, row(&s)]
    };
    let short = run(false);
    let long = run(true);
    for i in [0, 1] {
        delta(short[i], long[i], [1, 0, 1]);
    }
    delta(short[2], long[2], [1, 1, 0]);
}

thread_local! {
    static OBSERVED: Cell<Option<usize>> = const { Cell::new(None) };
}

fn install_pause(s: &mut Session) {
    s.register_builtin(BuiltinSpec::ordinary(
        "PauseTrial",
        "Pause after checkpoint capture.",
        |s, _, _| {
            s.vm_pause_handle().unwrap().request_pause();
            Ok(Expr::small_integer(0))
        },
        MemoryGrowthContract::NonAmplifying,
    ));
}

#[derive(Clone, Copy)]
enum Exit {
    Cancel,
    Resume,
    Return,
}

fn observe(file: &str, query: &str, exit: Exit, armed: bool, long: bool) -> usize {
    let mut s = prepared(file, long);
    install_pause(&mut s);
    s.register_builtin(BuiltinSpec::ordinary(
        "SampleKeyOwner",
        "Record a rollback observation outside the transaction.",
        |s, _, _| {
            let [total, ..] = row(s);
            OBSERVED.with(|sample| assert!(sample.replace(Some(total)).is_none()));
            Ok(Expr::small_integer(1))
        },
        MemoryGrowthContract::NonAmplifying,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "NativeTrial",
        "Enter the non-VM ValueQ.",
        |s, _, _| s.eval_value_q(&[Expr::call(system_expr("SampleKeyOwner"), vec![])]),
        MemoryGrowthContract::NonAmplifying,
    ));
    let source = if armed {
        format!("MemoryConstrained[{query},{HIGH}]")
    } else {
        query.to_owned()
    };
    match exit {
        Exit::Cancel => {
            let handle = s.request_cancel_handle();
            suspended(s.eval_request(&source), "one");
            handle.cancel();
            s.finish_cancelled_pending_evaluation_request().unwrap();
        }
        Exit::Resume => {
            let paused = s.eval_request(&source).unwrap_err();
            assert!(matches!(paused.error, SessionRequestError::Paused));
            assert_eq!(
                s.resume_paused_vm_request(false).unwrap().value,
                system_expr("True")
            );
        }
        Exit::Return => {
            assert_eq!(s.eval_request(&source).unwrap().value, system_expr("True"));
        }
    }
    idle(&mut s);
    OBSERVED.with(Cell::take).unwrap()
}

#[test]
fn abandoned_file_keeps_the_snapshot_during_guest_cleanup() {
    let run = |long| {
        observe(
            r#"WithCleanup[InputString["one"],SampleKeyOwner[]]"#,
            r#"Get["Key`"]"#,
            Exit::Cancel,
            true,
            long,
        )
    };
    assert_eq!(run(true), run(false) + 2 * EXTRA);
}

#[test]
fn value_q_retains_its_own_loader_copy_through_rollback() {
    for query in [
        "ValueQ[SampleKeyOwner[]]",
        "NativeTrial[]",
        r#"ValueQ[WithCleanup[InputString["one"],SampleKeyOwner[]]]"#,
    ] {
        for armed in [false, true] {
            let run = |long| observe("", query, Exit::Return, armed, long);
            assert_eq!(run(true), run(false) + 2 * EXTRA, "{query}, armed={armed}");
        }
    }
}

#[test]
fn detaching_a_file_during_a_trial_shares_any_existing_wake_marker() {
    // On debugger wake, the old resuming queue outlives the cleanup.
    // Live, file and trial each retain one key throughout that cleanup.
    for (prefix, exit) in [("", Exit::Return), ("PauseTrial[];", Exit::Resume)] {
        let file = format!(r#"{prefix}WithCleanup[InputString["one"],SampleKeyOwner[]]"#);
        for armed in [false, true] {
            let get = |long| observe(&file, r#"ValueQ[Get["Key`"]]"#, exit, armed, long);
            assert_eq!(get(true), get(false) + 3 * EXTRA, "{prefix}, armed={armed}");
        }
    }
}

#[test]
fn debugger_reparks_a_trial_with_one_copy_and_releases_it_on_restore() {
    let run = |armed, long| {
        let mut s = prepared("", long);
        install_pause(&mut s);
        let query = "ValueQ[PauseTrial[];MemoryInUse[];1];MemoryInUse[]";
        let source = if armed {
            format!("MemoryConstrained[{query},{HIGH}]")
        } else {
            query.into()
        };
        let paused = s.eval_request(&source).unwrap_err();
        assert!(matches!(paused.error, SessionRequestError::Paused));
        let first = row(&s);
        let paused = s.resume_paused_vm_request(true).unwrap_err();
        assert!(matches!(paused.error, SessionRequestError::Paused));
        let second = row(&s);
        let result = s.resume_paused_vm_request(false).unwrap();
        idle(&mut s);
        (
            first,
            second,
            expr_as_non_negative_usize(&result.value).unwrap(),
            row(&s),
        )
    };
    for armed in [true, false] {
        let a = run(armed, false);
        let b = run(armed, true);
        delta(a.0, b.0, [2, 1, 1]);
        delta(a.1, b.1, [2, 1, 1]);
        assert_eq!(b.2, a.2 + EXTRA);
        delta(a.3, b.3, [1, 1, 0]);
    }
}

#[test]
fn a_native_caller_can_inspect_or_discard_a_wait_before_handoff() {
    thread_local! {
        static STEPS: RefCell<Vec<[usize; 3]>> = const { RefCell::new(Vec::new()) };
    }
    let run = |long, reserve, armed| {
        let mut s = prepared(r#"WithCleanup[InputString["one"],SampleDiscard[]]"#, long);
        s.register_builtin(BuiltinSpec::ordinary(
            "SampleDiscard",
            "Sample a rollback after detaching the borrowed child.",
            |s, _, _| {
                STEPS.with(|r| r.borrow_mut().push(row(s)));
                Ok(Expr::small_integer(0))
            },
            MemoryGrowthContract::NonAmplifying,
        ));
        s.register_builtin(BuiltinSpec::ordinary_with_hold(
            "DiscardChild",
            "Admit a caller while the machine is borrowed.",
            HoldAttribute::HoldAll,
            |s, _, args| {
                assert!(matches!(
                    s.evaluate(args[0].clone()),
                    Err(EvalError::InputRequired { .. })
                ));
                STEPS.with(|r| r.borrow_mut().push(row(s)));
                if args.len() > 1 {
                    s.reserve_vm_child();
                    STEPS.with(|r| r.borrow_mut().push(row(s)));
                }
                s.discard_nested_input();
                STEPS.with(|r| r.borrow_mut().push(row(s)));
                Ok(Expr::small_integer(77))
            },
            MemoryGrowthContract::Delegated,
        ));
        let extra = if reserve { ",1" } else { "" };
        let query = format!(r#"DiscardChild[Get["Key`"]{extra}]"#);
        let source = if armed {
            format!("MemoryConstrained[{query},{HIGH}]")
        } else {
            query
        };
        assert_eq!(
            s.eval_request(&source).unwrap().value,
            Expr::small_integer(77)
        );
        idle(&mut s);
        STEPS.with(RefCell::take)
    };
    for (reserve, armed) in [(true, false), (false, false), (true, true), (false, true)] {
        let short = run(false, reserve, armed);
        let long = run(true, reserve, armed);
        eprintln!("reserved={reserve} armed={armed} {short:?} -> {long:?}");
        let n = 3 + usize::from(reserve);
        assert_eq!((short.len(), long.len()), (n, n));
        delta(short[0], long[0], [2, 1, 0]);
        if reserve {
            delta(short[1], long[1], [2, 1, 1]);
        }
        delta(short[n - 2], long[n - 2], [2, 1, 0]);
        delta(short[n - 1], long[n - 1], [1, 1, 0]);
    }
}
