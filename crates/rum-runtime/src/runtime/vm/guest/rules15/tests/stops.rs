use super::accounting::owners;
use super::*;
use crate::runtime::EvalTerminationReason;
use crate::runtime::vm::machine::probe::POLL_HOOK;
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static POLLS: Cell<usize> = const {Cell::new(0)};
    static CANCEL: Cell<usize> = const {Cell::new(0)};
}

fn at_poll<R>(point: usize, run: impl FnOnce() -> R) -> R {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            POLL_HOOK.set(None);
        }
    }
    POLLS.set(0);
    CANCEL.set(point);
    assert!(POLL_HOOK.get().is_none());
    POLL_HOOK.set(Some(|s| {
        POLLS.set(POLLS.get() + 1);
        if POLLS.get() == CANCEL.get() {
            assert!(s.interrupt_armed);
            s.request_cancel_handle().cancel();
        }
    }));
    let _restore = Restore;
    run()
}

// Delimit the checked interval independently, from ordinary entry to ordinary
// return. Use its absolute poll ordinal in the *same* accepted expression on
// both arms. This needs no synthetic poll or read-entry hook in the evaluator.
fn ordinary_start(width: usize, source: &str, public: bool) -> usize {
    let (mut s, val) = fixture(width);
    s.eval_request("journal=0").unwrap();
    let _debug = s.vm_pause_handle().unwrap();
    let _ticket = s.request_cancel_handle();
    s.clear_evaluation_caches();
    let window = Rc::new(Cell::new(None));
    let observed = window.clone();
    let mut depth = None;
    let watch = Box::new(move |m: &mut Machine, _: &mut Session| {
        if let Some((d, start)) = depth {
            if m.frames.len() < d {
                observed.set(Some((start, POLLS.get() - start)));
                depth = None;
            }
        } else if matches!(m.frames.last(),Some(Frame::Code(c)) if c.pc==0 && m.program.blocks[c.block].root.as_ref()==Some(&val))
        {
            assert!(observed.get().is_none());
            depth = Some((m.frames.len(), POLLS.get()));
        }
        Ok(())
    });
    if public {
        with_turn_observer(watch, || at_poll(0, || s.eval_request(source))).unwrap();
    } else {
        s.activate_pending_accepted_request().unwrap();
        s.begin_top_level_interrupt_budget();
        let mut m = Machine::new(&s, s.lower_text(source).unwrap()).unwrap();
        assert!(matches!(
            with_turn_observer(watch, || at_poll(0, || m.run_until_input(&mut s))),
            Err(EvalError::InputRequired { .. })
        ));
    }
    let (start, turns) = window.get().expect("missing ordinary rule list interval");
    assert_eq!(turns, 4 + 8 * width);
    start
}

#[test]
fn checked_turns_preserve_reply_next_request_and_walked_owners() {
    let _entry = NativeStackEntry::enter();
    let source = "WithCleanup[WithCleanup[g,journal=10*journal+1],journal=10*journal+2]";
    for width in [1, 3, 16] {
        let start = ordinary_start(width, source, true);
        let turns = 4 + 8 * width;
        for point in 0..=turns {
            let mut reference = None;
            for ordinary in [true, false] {
                let (mut s, val) = fixture(width);
                s.eval_request("journal=0").unwrap();
                let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
                let _ticket = s.request_cancel_handle();
                s.clear_evaluation_caches();
                let response = at_poll(if point == 0 { 0 } else { start + point }, || {
                    s.eval_request(source)
                })
                .unwrap();
                if point == 0 {
                    assert_eq!(response.value, val);
                } else {
                    assert_eq!(response.termination, Some(EvalTerminationReason::Cancelled));
                }
                let snapshot = owners(&s);
                let next = s.eval_request("{journal,g}").unwrap();
                let record = (response, next, snapshot, POLLS.get());
                if ordinary {
                    reference = Some(record);
                } else {
                    assert_eq!(reference, Some(record), "width {width} turn {point}");
                }
            }
        }
        println!("width {width}: completion and all {turns} cancellations agree");
    }
}

#[test]
fn returned_and_cancelled_caller_capacity_schedule() {
    let _entry = NativeStackEntry::enter();
    let mut schedules = 0;
    for (width, prefix) in [(3, 0), (3, 2), (16, 0), (16, 5)] {
        let source = format!(r#"{{{}g}};InputString["after"]"#, "0,".repeat(prefix));
        let start = ordinary_start(width, &source, false);
        for point in 0..=4 + 8 * width {
            let mut reference = None;
            for ordinary in [true, false] {
                let (mut s, val) = fixture(width);
                s.eval_request("journal=0").unwrap();
                let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
                let _ticket = s.request_cancel_handle();
                s.clear_evaluation_caches();
                s.activate_pending_accepted_request().unwrap();
                s.begin_top_level_interrupt_budget();
                let mut m = Machine::new(&s, s.lower_text(&source).unwrap()).unwrap();
                let mark = m.program.watermark();
                m.program.observed_body = Some((val, 0, 0));
                let res = at_poll(if point == 0 { 0 } else { start + point }, || {
                    m.run_until_input(&mut s)
                });
                if point == 0 {
                    assert!(
                        matches!(res,Err(EvalError::InputRequired{request}) if request.prompt=="after")
                    );
                } else {
                    assert!(matches!(res, Err(EvalError::Cancelled)));
                }
                assert_eq!(
                    m.program.observed_body.as_ref().unwrap().1,
                    usize::from(ordinary)
                );
                let caps = (
                    m.values.capacity(),
                    m.frames.capacity(),
                    m.program.blocks.capacity(),
                    m.program.temporaries.capacity(),
                    m.program.watermark(),
                );
                assert!(m.active_evaluations.is_empty());
                assert_eq!(m.program.watermark(), mark);
                if (1..=4).contains(&point) {
                    assert_eq!(caps.1, 4, "missing live Code frame at poll {point}");
                }
                if ordinary {
                    reference = Some(caps);
                } else {
                    assert_eq!(
                        reference,
                        Some(caps),
                        "width={width} prefix={prefix} poll={point}"
                    );
                }
                if point == 0 && !ordinary {
                    println!("returned width={width} prefix={prefix} caps={caps:?}");
                }
            }
            schedules += 1;
        }
    }
    assert_eq!(schedules, 324);
    println!("{schedules} paired caller schedules matched");
}

#[test]
fn cancelled_read_retires_only_its_key_before_unwinding_the_parent() {
    let _entry = NativeStackEntry::enter();
    for point in [1, 14, 28] {
        let (mut s, value) = fixture(3);
        let _ticket = s.request_cancel_handle();
        s.activate_pending_accepted_request().unwrap();
        s.begin_top_level_interrupt_budget();
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        let parent = Expr::symbol("parent");
        let epoch = s.evaluation_epoch;
        m.active_evaluations
            .enter(1, epoch, parent.clone())
            .unwrap();
        assert!(matches!(
            at_poll(point, || m.read_rules15(&mut s, g(), &value)),
            Err(EvalError::Cancelled)
        ));
        assert!(matches!(
            m.active_evaluations.enter(2, epoch, parent),
            Err(EvalError::EvaluationCycleDetected { .. })
        ));
        // The caller has not run its error cleanup yet.
        m.active_evaluations
            .enter(2, epoch, Expr::Atom(Atom::Symbol(g())))
            .expect("cancelled key leaked into caller");
        assert!(m.values.is_empty());
    }
}

#[test]
fn interrupted_resumption_leaves_the_queued_pause_for_the_next_request() {
    for cancel in [false, true] {
        for ordinary in [true, false] {
            let (mut s, _) = fixture(3);
            let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
            let _ticket = s.request_cancel_handle();
            assert!(matches!(
                s.eval_request(r#"g;InputString["wait"];g"#)
                    .unwrap_err()
                    .error,
                SessionRequestError::InputRequired { .. }
            ));
            let mut armed = false;
            let res = with_turn_observer(
                Box::new(move |_, s| {
                    if !armed {
                        s.vm_pause_handle().unwrap().request_pause();
                        s.eval_deadline = Some(std::time::Instant::now());
                        if cancel {
                            s.request_cancel_handle().cancel();
                        }
                        armed = true;
                    }
                    Ok(())
                }),
                || s.resume_eval_request_with_input("ok"),
            )
            .unwrap();
            assert_eq!(
                res.termination,
                Some(if cancel {
                    EvalTerminationReason::Cancelled
                } else {
                    EvalTerminationReason::TimeConstraint
                })
            );
            assert_eq!(
                s.eval_request("17").unwrap_err().error,
                SessionRequestError::Paused
            );
            assert_eq!(
                s.resume_paused_vm_request(false).unwrap().value,
                Expr::small_integer(17)
            );
        }
    }
}

#[test]
fn cold_key_insertion_occurs_at_the_original_checked_turn() {
    let _entry = NativeStackEntry::enter();
    for ordinary in [true, false] {
        let (mut s, value) = fixture(3);
        let _debug = ordinary.then(|| s.vm_pause_handle().unwrap());
        // The same observer is called by the original dispatch and the private
        // polls. A shift can preserve total polls but not these cold insertions.
        let mut m = Machine::new(&s, Expr::small_integer(0)).unwrap();
        m.frames.clear();
        s.clear_evaluation_caches();
        POLLS.set(0);
        POLL_HOOK.set(Some(|s| {
            let n = POLLS.get() + 1;
            POLLS.set(n);
            for i in 1..=3 {
                assert_eq!(
                    s.stable_symbol_cache
                        .contains_key(&Symbol::new("Global`", format!("k{i}"))),
                    n > 4 + 8 * (i - 1),
                    "key {i} at checked turn {n}"
                );
            }
        }));
        m.push_own_value(&mut s, g(), value.clone()).unwrap();
        assert_eq!(m.run_until_input(&mut s).unwrap(), value);
        POLL_HOOK.set(None);
        assert_eq!(POLLS.get(), 28);
    }
}
