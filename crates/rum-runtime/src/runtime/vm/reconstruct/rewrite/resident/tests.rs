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
use std::time::{Duration, Instant};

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
    static SHORTCUTS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn note_shortcut() {
    SHORTCUTS.with(|count| count.set(count.get() + 1));
}

pub(super) fn take_shortcuts() -> usize {
    SHORTCUTS.with(|count| {
        let value = count.get();
        count.set(0);
        value
    })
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

#[test]
fn an_unobserved_qualified_replace_completes_the_root_without_leaf_turns() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let _ = take_shortcuts();
    let value = run(&mut s, "Replace[{7,-2,19}, z -> 0, {1}]");
    assert_eq!(value, s.lower_text("{7,-2,19}").unwrap());
    assert_eq!(take_shortcuts(), 1);
    assert_eq!(s.rewrite_rebuilds_elided, 1);
}

#[test]
fn observed_or_changed_state_declines_the_resident_root_shortcut() {
    let _entry = NativeStackEntry::enter();
    for setting in [
        "canonical",
        "observed",
        "trace",
        "monitor",
        "meter",
        "deadline",
        "inner-time",
        "pass-limit",
        "debugger",
        "defined",
        "dynamic",
        "removed",
        "stub",
        "key-attrs",
        "list-attrs",
    ] {
        let mut s = session();
        let z = Symbol::new("Global`", "z");
        let source = "Replace[{7,-2,19}, z -> 0, {1}]";
        match setting {
            "trace" => s.enable_tracing(true),
            "monitor" => {
                s.push_accounted_monitor_scope(MonitorScope {
                    display_expr: Expr::small_integer(1),
                    evaluation_monitor: None,
                    step_monitor: None,
                    last_display: None,
                });
                s.monitor_callbacks_enabled = false;
            }
            "meter" => stops::meter(&mut s),
            "deadline" => s.eval_deadline = Some(Instant::now() + Duration::from_secs(60)),
            "inner-time" => {
                s.current_time_deadline = Some(Instant::now() + Duration::from_secs(60))
            }
            "pass-limit" => s.resource_limits.evaluation_pass_limit = 1,
            "debugger" => {
                let _handle = s.vm_pause_handle().unwrap();
            }
            "defined" => {
                s.eval_text("z = 2").unwrap();
            }
            "dynamic" => {
                s.push_dynamic_own_value_binding(z, None);
            }
            "removed" => {
                s.removed_symbols.insert(z);
            }
            "stub" => {
                s.declared_stubs.insert(z);
            }
            "key-attrs" => {
                s.set_attribute_set_for_symbol(
                    z,
                    s.attribute_set_for_symbol(&z).with(Attribute::Orderless),
                );
            }
            "list-attrs" => {
                let list = Symbol::system("List");
                s.set_attribute_set_for_symbol(
                    list,
                    s.attribute_set_for_symbol(&list).with(Attribute::Orderless),
                );
            }
            _ => (),
        }
        let _ = take_shortcuts();
        let (value, log) = if setting == "observed" {
            let (value, log) = observed(|| run(&mut s, source));
            (Some(value), log)
        } else if setting == "pass-limit" {
            let expr = s.lower_text(source).unwrap();
            let result = Machine::new(&s, expr).unwrap().run_until_input(&mut s);
            assert!(matches!(
                result,
                Err(EvalError::EvaluationPassLimitExceeded { limit: 1 })
            ));
            (None, Vec::new())
        } else {
            (Some(run(&mut s, source)), Vec::new())
        };
        let shortcuts = take_shortcuts();
        assert_eq!(shortcuts, usize::from(setting == "canonical"), "{setting}");
        assert_eq!(!log.is_empty(), setting == "observed", "{setting}");
        if setting == "canonical" {
            assert_eq!(value.unwrap(), s.lower_text("{7,-2,19}").unwrap());
        }
    }
}
