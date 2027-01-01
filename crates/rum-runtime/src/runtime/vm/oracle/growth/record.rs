//! A subscription owns one request. Its storage is outside S. No debug
//! adapter, extra grant, Session field or permanent request state is installed.
use super::*;
use crate::runtime::{
    RequestInterruptState, SessionEvalResponse, SessionRequestError, SessionRequestFailure,
    SuspensionGeneration,
};
use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

thread_local! {
    static ACTIVE: RefCell<Option<Recording>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wake {
    request: u64,
    segment: usize,
    slot: (SuspensionGeneration, usize),
    installation: u64,
}

pub(super) struct Recording {
    session: Arc<RequestInterruptState>,
    request: u64,
    segment: usize,
    pub(super) stack: Vec<Key>,
    suspended: Vec<usize>,
    pub(super) waiting: Option<Wake>,
    pub(super) events: Vec<Event>,
    fault: Option<(usize, plan::Fault)>,
    pub(super) observed_prefix: Vec<rum_core::WeakSharedArgs>,
}

type Outcome = Result<SessionEvalResponse, SessionRequestFailure>;

pub(super) fn observe(s: &mut Session, input: &str) -> (Outcome, Recording) {
    Recording::new(s).run(s, |s| s.eval_request(input))
}

impl Recording {
    fn new(s: &Session) -> Self {
        // Only an ID source, never a receipt or a shared list of projections.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let request = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("test subscription IDs exhausted");
        let session = Arc::clone(&s.request_interrupt_control.borrow());
        Recording {
            session,
            request,
            segment: 0,
            stack: vec![],
            suspended: vec![],
            waiting: None,
            events: vec![],
            fault: None,
            observed_prefix: vec![],
        }
    }

    fn belongs_to(&self, s: &Session) -> bool {
        Arc::ptr_eq(&self.session, &s.request_interrupt_control.borrow())
    }

    pub(super) fn matches(&self, s: &Session, token: Wake) -> bool {
        self.belongs_to(s)
            && self.waiting == Some(token)
            && s.vm_input_slot() == Some(token.slot)
            && s.engine.generation() == token.installation
    }

    pub(super) fn resume(mut self, s: &mut Session, token: Wake, input: &str) -> (Outcome, Self) {
        // An invalid subscription can neither suppress a real wake nor lend
        // the new activation old events. Let the VM decide the actual result.
        if self.matches(s, token) {
            self.waiting = None;
            self.segment += 1;
        } else {
            self = Self::new(s);
        }
        self.run(s, |s| s.resume_eval_request_with_input(input))
    }

    fn capture(
        self,
        s: &mut Session,
        run: impl FnOnce(&mut Session) -> Outcome,
    ) -> (std::thread::Result<Outcome>, Self) {
        let outer = ACTIVE.replace(Some(self));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(s)));
        let log = ACTIVE.replace(outer).unwrap();
        (result, log)
    }

    fn run(self, s: &mut Session, run: impl FnOnce(&mut Session) -> Outcome) -> (Outcome, Self) {
        let (result, mut log) = self.capture(s, run);
        let result = result.unwrap_or_else(|p| std::panic::resume_unwind(p));
        assert!(log.stack.is_empty());
        // A rejected overlapping request can still see the first request's
        // parked slot. Only this evaluation's own input stop earns a token.
        if matches!(
            &result,
            Err(SessionRequestFailure {
                error: SessionRequestError::InputRequired { .. },
                ..
            })
        ) && log.belongs_to(s)
        {
            log.waiting = s.vm_input_slot().map(|slot| Wake {
                request: log.request,
                segment: log.segment,
                slot,
                installation: s.engine.generation(),
            });
        }
        (result, log)
    }

    pub(super) fn emit(&mut self, action: Action) {
        let key = *self.stack.last().unwrap();
        self.events.push(Event {
            at: self.events.len(),
            key,
            action,
        });
    }
}

pub(super) fn inject(
    s: &mut Session,
    input: &str,
    at: usize,
    fault: plan::Fault,
) -> (std::thread::Result<Outcome>, Recording) {
    let mut recording = Recording::new(s);
    recording.fault = Some((at, fault));
    recording.capture(s, |s| s.eval_request(input))
}

pub(super) fn fault(s: &Session) -> Option<plan::Fault> {
    ACTIVE.with_borrow(|active| {
        let log = active.as_ref()?;
        let (index, fault) = log.fault?;
        let acquired = log
            .events
            .iter()
            .filter(|e| matches!(e.action, Action::Plan(plan::Step::Acquired(_))))
            .count();
        (log.belongs_to(s) && index == acquired).then_some(fault)
    })
}

// The reserve indices are followed by one index per actual pushed item.
// Keep only weak references, so the probe cannot keep the prefix alive.
pub(super) fn after_push(s: &Session, items: &[Expr]) {
    let Some(Expr::Call { args, .. }) = items.last() else {
        return;
    };
    let trigger = ACTIVE.with_borrow_mut(|active| {
        let log = active.as_mut().filter(|l| l.belongs_to(s))?;
        let (index, fault) = log.fault?;
        let key = log.stack.last()?;
        if !matches!(key.owner, Some((Place::Extract, _)))
            || !matches!(key.phase, Some((Phase::Select, _)))
        {
            return None;
        }
        log.observed_prefix.push(args.downgrade());
        let operations = log
            .events
            .iter()
            .filter(|e| matches!(e.action, Action::Plan(plan::Step::Acquired(_))))
            .count();
        (operations + items.len() == index + 1).then_some(fault)
    });
    match trigger {
        Some(plan::Fault::Unwind) => panic!("partial Extract result"),
        Some(plan::Fault::Cancel) => s.request_cancel_handle().cancel(),
        _ => (),
    }
}

pub(super) fn current(f: impl FnOnce(&mut Recording)) {
    ACTIVE.with_borrow_mut(|active| {
        if let Some(log) = active {
            f(log);
        }
    });
}

pub(super) fn emit(s: &Session, f: impl FnOnce() -> Action) {
    ACTIVE.with_borrow_mut(|active| {
        let Some(log) = active else { return };
        if log.belongs_to(s) && log.stack.last().is_some_and(|k| k.owner.is_some()) {
            log.emit(f());
        }
    });
}

#[must_use]
pub(in crate::runtime) struct Scope(Option<Exit>);

enum Exit {
    Handler,
    Owner,
    Operation,
    Plan,
}

impl Drop for Scope {
    fn drop(&mut self) {
        let Some(exit) = self.0.take() else { return };
        ACTIVE.with_borrow_mut(|active| {
            let log = active.as_mut().unwrap();
            if matches!(exit, Exit::Operation) {
                plan::close_operation(log);
            }
            log.emit(match exit {
                Exit::Plan => Action::Plan(plan::Step::End),
                Exit::Handler => Action::Return,
                Exit::Owner => Action::Release,
                Exit::Operation => Action::End,
            });
            log.stack.pop();
        });
    }
}

fn push(
    s: &Session,
    exit: Exit,
    frame: impl FnOnce(&mut Recording) -> Option<(Key, Action)>,
) -> Scope {
    Scope(ACTIVE.with_borrow_mut(|active| {
        let log = active.as_mut().filter(|log| log.belongs_to(s))?;
        let (key, action) = frame(log)?;
        log.stack.push(key);
        log.emit(action);
        Some(exit)
    }))
}

fn binding(s: &Session, name: Symbol) -> Option<u64> {
    crate::runtime::vm::routes::descriptor(&name)
        .map(|d| s.engine.head_generation(d))
        .or_else(|| s.engine.extension_epoch(name))
}

pub(in crate::runtime) fn enter_handler(s: &Session, head: &Expr) -> Scope {
    enter(s, || crate::runtime::expr_as_symbol(head).copied())
}

pub(in crate::runtime) fn enter_table(s: &Session) -> Scope {
    enter(s, || Some(Symbol::system("Table")))
}

fn enter(s: &Session, name: impl FnOnce() -> Option<Symbol>) -> Scope {
    push(s, Exit::Handler, |log| {
        let name = name()?;
        Some((
            Key {
                request: log.request,
                segment: log.segment,
                call: log.events.len(),
                parent: log.stack.last().map(|k| k.call),
                name,
                generation: binding(s, name),
                owner: None,
                phase: None,
            },
            Action::Enter,
        ))
    })
}

// Only the test continuation carries this ticket. Resume the invocation,
// never an old phase, builder or admission. The real VM slot is checked by
// Recording::resume before the continuation can see its original recording.
pub(super) type Ticket = (u64, usize);

pub(super) fn suspend(s: &Session) -> Option<Ticket> {
    ACTIVE.with_borrow_mut(|active| {
        let log = active.as_mut().filter(|log| log.belongs_to(s))?;
        let key = log.stack.last()?;
        assert_eq!(key.owner, None);
        let at = log.events.len();
        log.suspended.push(at);
        log.emit(Action::Suspend);
        Some((log.request, at))
    })
}

pub(super) fn reenter(s: &Session, ticket: Option<Ticket>) -> Scope {
    push(s, Exit::Handler, |log| {
        let (request, at) = ticket?;
        let index = log.suspended.iter().position(|&id| id == at)?;
        let mut key = log.events[at].key;
        if request != log.request
            || key.segment >= log.segment
            || binding(s, key.name) != key.generation
        {
            return None;
        }
        log.suspended.swap_remove(index);
        key.segment = log.segment;
        Some((key, Action::Resume))
    })
}

pub(in crate::runtime) fn owner(s: &Session, place: Place) -> Scope {
    push(s, Exit::Owner, |log| {
        let mut key = *log.stack.last()?;
        key.owner = Some((place, log.events.len()));
        key.phase = None;
        Some((key, Action::Open))
    })
}

pub(in crate::runtime) fn plan_lifetime(s: &Session, n: usize) -> Scope {
    push(s, Exit::Plan, |log| {
        let key = *log.stack.last()?;
        key.owner?;
        Some((key, Action::Plan(plan::Step::Start(n))))
    })
}

pub(in crate::runtime) fn begin(s: &Session, phase: Phase) -> Scope {
    push(s, Exit::Operation, |log| {
        let mut key = *log.stack.last()?;
        key.owner?;
        key.phase = Some((phase, log.events.len()));
        Some((key, Action::Begin))
    })
}
