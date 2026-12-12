use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::{
    frames::Frame,
    machine::{
        Machine,
        probe::{POLL_HOOK, with_turn_observer},
    },
};
use std::cell::{Cell, RefCell};

mod admission;
mod owners;
mod parked;
mod retirement;
mod stops;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum Turn {
    Root,
    Visit,
    Reject,
    Finish,
}

thread_local! {
    static POLLS: Cell<usize> = const { Cell::new(0) };
    static ISSUED: RefCell<Option<Vec<(Turn, usize)>>> = const { RefCell::new(None) };
}

pub(super) fn note(turn: Turn) {
    ISSUED.with_borrow_mut(|log| {
        if let Some(log) = log {
            log.push((turn, POLLS.get()));
        }
    });
}

fn observed<T>(run: impl FnOnce() -> T) -> (T, Vec<(Turn, usize)>) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ISSUED.take();
            POLL_HOOK.set(None);
        }
    }
    assert!(POLL_HOOK.get().is_none());
    let _reset = Reset;
    POLLS.set(0);
    POLL_HOOK.set(Some(|_| POLLS.set(POLLS.get() + 1)));
    ISSUED.replace(Some(Vec::new()));
    (run(), ISSUED.take().unwrap())
}

fn session() -> Session {
    let mut s = Session::new_suspension_vm();
    test_builtins::register_test_vm_template_builtins(&mut s);
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    test_builtins::register_test_rewrite_builtins(&mut s);
    s.bind_core_vm_builtins();
    s
}

fn run(s: &mut Session, source: &str) -> Expr {
    let expr = s.lower_text(source).unwrap();
    Machine::new(s, expr).unwrap().run_until_input(s).unwrap()
}

/// Return the unissued phase and the length of the *completed* child prefix.
fn pending(m: &Machine) -> Option<(Turn, usize)> {
    let Frame::Reconstruct(c) = m.frames.last()? else {
        return None;
    };
    let r = c.rewrite.as_ref()?;
    let turn = match c.work.last()? {
        Work::Rewrite(Task::Options(..)) => Turn::Root,
        Work::Rewrite(Task::Visit(_, 1)) => Turn::Visit,
        Work::Rewrite(Task::Scan(_, 1, 0)) => Turn::Reject,
        Work::Rewrite(Task::Scan(_, 1, 1)) => Turn::Finish,
        _ => return None,
    };
    Some((turn, r.completed.len()))
}

#[test]
fn a_rejected_leaf_completes_in_its_checked_scan_slot() {
    use Turn::*;
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let (value, log) = observed(|| run(&mut s, "Replace[{7,-2,19}, z -> 0, {1}]"));
    assert_eq!(value, s.lower_text("{7,-2,19}").unwrap());
    let turns: Vec<_> = log.iter().map(|&(turn, _)| turn).collect();
    assert_eq!(
        turns,
        [
            Root, Visit, Reject, Finish, Visit, Reject, Finish, Visit, Reject, Finish
        ],
        "correct value {value}, in-place certificate"
    );
    // Qualification is followed by the ordinary Visit(root), then one checked
    // turn apiece. Count the actual interrupt loads, not calls to advance.
    assert_eq!(log[1].1 - log[0].1, 2);
    assert!(log[1..].windows(2).all(|pair| pair[1].1 == pair[0].1 + 1));
}
