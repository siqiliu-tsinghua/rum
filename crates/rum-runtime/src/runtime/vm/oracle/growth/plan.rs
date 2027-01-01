//! Measure actual allocation identities and capacity, including the interval
//! when an empty singleton buffer has been acquired but not yet linked.
use super::*;
use record::{Recording, current};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Buffer {
    pub address: usize,
    pub capacity: usize,
    pub stride: usize,
}

impl Buffer {
    fn read<T>(v: &Vec<T>) -> Self {
        Self {
            address: v.as_ptr() as usize,
            capacity: v.capacity(),
            stride: size_of::<T>(),
        }
    }

    pub(super) fn bytes(self) -> usize {
        self.capacity.checked_mul(self.stride).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Storage {
    pub outer: Buffer,
    pub linked: usize,
    pub inner: usize,
}

impl Storage {
    fn read<T>(v: &Vec<Vec<T>>) -> Self {
        assert!(v.iter().all(|path| path.len() == 1));
        Self {
            outer: Buffer::read(v),
            linked: v.len(),
            inner: v.iter().map(|path| Buffer::read(path).bytes()).sum(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Parse,
    Start(usize),
    Attempt(Storage, usize),
    Acquired(Buffer),
    Failed,
    Discard(Buffer),
    Linked(Storage, Buffer),
    Source(usize),
    Live(Storage, Buffer),
    Unwind,
    Dropping(Storage),
    Released(Buffer),
    End,
}

pub(in crate::runtime) fn plan_attempt<T>(s: &Session, plan: &Vec<Vec<T>>, count: usize) {
    emit(s, || {
        Action::Plan(Step::Attempt(Storage::read(plan), count))
    });
}

pub(in crate::runtime) fn reserve_failed(s: &Session) {
    emit(s, || Action::Plan(Step::Failed));
}

pub(in crate::runtime) fn acquired<T>(s: &Session, target: &Vec<T>) {
    let fault = record::fault(s);
    emit(s, || {
        assert!(target.is_empty());
        Action::Plan(Step::Acquired(Buffer::read(target)))
    });
    match fault {
        Some(Fault::Unwind) => panic!("unlinked Extract buffer"),
        Some(Fault::Cancel) => s.request_cancel_handle().cancel(),
        _ => (),
    }
}

pub(in crate::runtime) fn linked<T>(s: &Session, plan: &Vec<Vec<T>>) {
    emit(s, || {
        Action::Plan(Step::Linked(
            Storage::read(plan),
            Buffer::read(plan.last().unwrap()),
        ))
    });
}

pub(in crate::runtime) fn discard<T>(s: &Session, target: &Vec<T>) {
    emit(s, || {
        assert!(target.is_empty());
        Action::Plan(Step::Discard(Buffer::read(target)))
    });
}

pub(in crate::runtime) fn selected_child(s: &Session, child: &Expr) {
    emit(s, || Action::Plan(Step::Source(weight(child))));
}

pub(in crate::runtime) fn plan_live<T>(s: &Session, plan: &Vec<Vec<T>>, result: &Expr) {
    emit(s, || {
        let Expr::Call { args, .. } = result else {
            panic!("missing result")
        };
        Action::Plan(Step::Live(Storage::read(plan), Buffer::read(args)))
    });
}

// The operation guard predates the local inner. On rejection or unwind,
// its drop runs after the unlinked Vec is gone, before the plan is dropped.
pub(super) fn close_operation(log: &mut Recording) {
    let key = *log.stack.last().unwrap();
    let Some((phase, start)) = key.phase else {
        return;
    };
    if !matches!(key.owner, Some((Place::Extract, _))) {
        return;
    }
    if phase == Phase::Inner {
        let mut unlinked = None;
        for event in &log.events[start..] {
            match event.action {
                Action::Plan(Step::Acquired(buf)) => unlinked = Some(buf),
                Action::Plan(Step::Linked(..)) => unlinked = None,
                _ => (),
            }
        }
        if let Some(buffer) = unlinked {
            log.emit(Action::Plan(Step::Released(buffer)));
        }
    }
    if std::thread::panicking() {
        log.emit(Action::Plan(Step::Unwind));
    }
}

pub(in crate::runtime) fn release_plan<T>(plan: &mut Vec<Vec<T>>) {
    current(|log| {
        let Some(key) = log.stack.last() else {
            return;
        };
        // An ordinary parsed spec outlives the ordinary result owner. Its
        // destructor also catches a temporary parse before plan admission
        // without adding a hook to the production parser.
        let selected = matches!(key.owner, Some((Place::Extract, start))
            if matches!(log.events.get(start + 1).map(|e| e.action),
                Some(Action::Plan(Step::Start(_)))));
        if !selected {
            if key.name == Symbol::system("Extract") {
                log.emit(Action::Plan(Step::Parse));
            }
            return;
        }
        log.emit(Action::Plan(Step::Dropping(Storage::read(plan))));
        let outer = std::mem::take(plan);
        let buffers: Vec<_> = outer
            .iter()
            .map(Buffer::read)
            .chain(std::iter::once(Buffer::read(&outer)))
            .filter(|b| b.capacity != 0)
            .collect();
        drop(outer);
        for buffer in buffers {
            log.emit(Action::Plan(Step::Released(buffer)));
        }
    });
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Fault {
    Excess,
    Failure,
    Unwind,
    Cancel,
}

// Exercise the real fallible reserve and the real post-allocation check.
// The observation continues to use the original admitted slot count.
pub(in crate::runtime) fn reserve_request(s: &Session, n: usize) -> usize {
    match record::fault(s) {
        Some(Fault::Excess) => n + 1,
        Some(Fault::Failure) => usize::MAX,
        _ => n,
    }
}
