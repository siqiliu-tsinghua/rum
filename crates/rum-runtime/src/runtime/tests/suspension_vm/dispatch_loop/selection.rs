//! Calibrate actual instruction fetches independently of issued PCs and turns.
use super::*;
use crate::runtime::vm::machine::probe::{Event, OBSERVE};
use std::cell::RefCell;

fn observe(m: &mut Machine, s: &mut Session) -> (Expr, Vec<Event>) {
    thread_local! { static LOG: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) }; }
    let old = OBSERVE.replace(Some(|event| LOG.with_borrow_mut(|log| log.push(event))));
    let value = m.run_until_input(s);
    OBSERVE.set(old);
    (value.unwrap(), LOG.take())
}

#[test]
fn three_simple_issues_take_four_checked_turns_or_two_batched_turns() {
    let _entry = NativeStackEntry::enter();
    use Event::{Fetch, Issue, Turn};
    for checked in [true, false] {
        let mut s = vm_session();
        if checked {
            s.current_memory_limit = Some(usize::MAX);
            s.note_accounting_arm();
        }
        let mut m = bare(
            &s,
            vec![
                Instruction::Push(Expr::small_integer(1)),
                Instruction::Discard,
                Instruction::Push(Expr::small_integer(2)),
            ],
        );
        let (value, events) = observe(&mut m, &mut s);
        assert_eq!(value, Expr::small_integer(2));
        let expected = if checked {
            vec![
                Turn,
                Fetch(0),
                Issue(0),
                Turn,
                Fetch(1),
                Issue(1),
                Turn,
                Fetch(2),
                Issue(2),
                Turn,
            ]
        } else {
            vec![
                Turn,
                Fetch(0),
                Issue(0),
                Fetch(1),
                Issue(1),
                Fetch(2),
                Issue(2),
                Turn,
            ]
        };
        assert_eq!(events, expected);
    }
}

#[test]
fn cold_input_at_entry_is_selected_once() {
    check_cold_input(true);
}

#[test]
fn cold_input_after_a_simple_predecessor_is_selected_once() {
    check_cold_input(false);
}

fn check_cold_input(at_entry: bool) {
    let _entry = NativeStackEntry::enter();
    use Event::{Fetch, Issue, Turn};
    let mut s = vm_session();
    s.queue_input_response("used");
    s.queue_input_response("saved");
    let mut ops = vec![];
    if !at_entry {
        ops.push(Instruction::Push(Expr::string("prompt")));
    }
    let cold = ops.len();
    ops.extend([
        Instruction::InputString(cold),
        Instruction::Discard,
        Instruction::Push(Expr::small_integer(7)),
    ]);
    let mut m = bare(&s, ops);
    let (value, events) = observe(&mut m, &mut s);
    assert_eq!(value, Expr::small_integer(7));
    let selections = events.iter().filter(|e| **e == Fetch(cold)).count();
    let issues = events.iter().filter(|e| **e == Issue(cold)).count();
    assert_eq!(
        (selections, issues),
        (1, 1),
        "cold pc={cold}: {selections} selections for {issues} issue(s)"
    );
    let mut expected = vec![Turn];
    if !at_entry {
        expected.extend([Fetch(0), Issue(0)]);
    }
    expected.extend([
        Fetch(cold),
        Issue(cold),
        Turn,
        Fetch(cold + 1),
        Issue(cold + 1),
        Fetch(cold + 2),
        Issue(cold + 2),
        Turn,
    ]);
    assert_eq!(events, expected);
    assert_eq!(
        s.eval_request("InputString[]").unwrap().value,
        Expr::string("saved")
    );
}

#[test]
fn interruption_on_a_cold_guest_edge_precedes_issue_and_print() {
    use crate::runtime::vm::guest::Op;
    thread_local! { static ISSUED: Cell<usize> = const { Cell::new(0) }; }
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let request = s.accept_cancellable_request().unwrap();
    s.install_accepted_request(request).unwrap();
    s.begin_top_level_interrupt_budget();
    let mut m = bare(
        &s,
        vec![
            Instruction::Push(Expr::string("late")),
            Instruction::Guest(Op::Primitive(Symbol::system("Print"), 1)),
        ],
    );
    let _probe = Probe::install(|s, _, _, _| s.request_cancel_handle().cancel());
    let old = OBSERVE.replace(Some(|e| {
        if let Event::Issue(_) = e {
            ISSUED.set(ISSUED.get() + 1);
        }
    }));
    let result = m.run_until_input(&mut s);
    OBSERVE.set(old);
    assert!(matches!(result, Err(EvalError::Cancelled)));
    assert_eq!(ISSUED.take(), 1, "only the push issued");
    assert!(s.prints().is_empty());
    s.take_active_accepted_request().unwrap().finish();
}

#[test]
fn input_polls_again_after_issue_and_preserves_the_queued_reply() {
    thread_local! { static CANCEL: RefCell<Option<RequestCancelHandle>> = const { RefCell::new(None) }; }
    let _entry = NativeStackEntry::enter();
    let mut s = vm_session();
    let request = s.accept_cancellable_request().unwrap();
    s.install_accepted_request(request).unwrap();
    s.begin_top_level_interrupt_budget();
    let mut m = bare(&s, vec![Instruction::InputString(0)]);
    s.queue_input_response("saved");
    CANCEL.replace(Some(s.request_cancel_handle()));
    let old = OBSERVE.replace(Some(|e| {
        if e == Event::Issue(0) {
            CANCEL.take().unwrap().cancel();
        }
    }));
    let result = m.run_until_input(&mut s);
    OBSERVE.set(old);
    assert!(matches!(result, Err(EvalError::Cancelled)));
    s.take_active_accepted_request().unwrap().finish();
    assert_eq!(
        s.eval_request("InputString[]").unwrap().value,
        Expr::string("saved")
    );
}
