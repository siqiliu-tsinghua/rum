//! Restricted recorder for the instrumented growth intervals. No allocator
//! visibility, route selection, enforcement or credit outside these tests.
use crate::runtime::{
    Session,
    debug_tools::resources::occurrence::{self, Bytes},
};
use rum_core::{Expr, Symbol};

mod plan;
mod record;
pub(in crate::runtime) use plan::{
    acquired, discard, linked, plan_attempt, plan_live, release_plan, reserve_failed,
    reserve_request, selected_child,
};
pub(in crate::runtime) use record::{begin, enter_handler, enter_table, owner, plan_lifetime};
use record::{emit, observe};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Place {
    Extract,
    ConstantTable,
    Retained,
    Fixture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) enum Phase {
    Outer,
    Inner,
    Select,
    Repeat,
    Reserve,
    Push,
    Publish,
    Checkpoint,
}

// Numbers are the positions of the opening events, unique even for two
// siblings of the same name, two builders or successive pushes in a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    request: u64,
    segment: usize,
    call: usize,
    parent: Option<usize>,
    name: Symbol,
    generation: Option<u64>,
    owner: Option<(Place, usize)>,
    phase: Option<(Phase, usize)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct State {
    len: usize,
    capacity: usize,
    // Occupied occurrences including their inline Expr slots.
    occupied: usize,
}

impl State {
    fn read(values: &[Expr], capacity: usize) -> Self {
        let occupied = values
            .iter()
            .map(weight)
            .try_fold(0usize, usize::checked_add)
            .unwrap();
        Self {
            len: values.len(),
            capacity,
            occupied,
        }
    }

    fn bytes(self) -> usize {
        let spare = self.capacity.checked_sub(self.len).unwrap();
        self.occupied
            .checked_add(spare.checked_mul(size_of::<Expr>()).unwrap())
            .unwrap()
    }
}

fn weight(value: &Expr) -> usize {
    match occurrence::expression(value) {
        Bytes::Exact(n) => n,
        Bytes::Invalid => panic!("invalid occurrence measurement"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    at: usize,
    key: Key,
    action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Plan(plan::Step),
    Enter,
    Suspend,
    Resume,
    Open,
    Begin,
    Project {
        bytes: usize,
        limit: Option<usize>,
    },
    Admit {
        session: usize,
        retained: usize,
        bytes: usize,
        limit: usize,
    },
    Attempt {
        before: State,
        additional: usize,
        receipt: Option<usize>,
    },
    Changed(State),
    Abandon(State),
    Transfer(State),
    End,
    Release,
    Return,
}

// Only the successful arm of the real checked comparison emits Admit.
// A projection by itself, including an unarmed Ok, carries no evidence.
pub(in crate::runtime) fn project(s: &Session, bytes: usize) {
    emit(s, || Action::Project {
        bytes,
        limit: s.active_memory_limit(),
    });
}

pub(in crate::runtime) fn admit(
    s: &Session,
    bytes: usize,
    session: usize,
    projected: usize,
    limit: usize,
) {
    emit(s, || {
        assert_eq!(
            occurrence::session_breakdown(s).total(),
            Bytes::Exact(session),
            "independent S"
        );
        Action::Admit {
            session,
            retained: projected - session - bytes,
            bytes,
            limit,
        }
    });
}

pub(in crate::runtime) fn attempt(
    s: &Session,
    values: &Vec<Expr>,
    additional: usize,
    receipt: impl FnOnce() -> Option<usize>,
) {
    emit(s, || Action::Attempt {
        before: State::read(values, values.capacity()),
        additional,
        receipt: receipt(),
    });
}

pub(in crate::runtime) fn changed(s: &Session, values: &Vec<Expr>) {
    emit(s, || {
        Action::Changed(State::read(values, values.capacity()))
    });
    record::after_push(s, values);
}

pub(in crate::runtime) fn abandon(s: &Session, values: &Vec<Expr>) {
    emit(s, || {
        Action::Abandon(State::read(values, values.capacity()))
    });
}

pub(in crate::runtime) fn transfer(s: &Session, values: &Vec<Expr>) {
    emit(s, || {
        Action::Transfer(State::read(values, values.capacity()))
    });
}

pub(in crate::runtime) fn repeat(s: &Session, count: usize) {
    emit(s, || Action::Attempt {
        before: State::default(),
        additional: count,
        receipt: None,
    });
}

pub(in crate::runtime) fn published(s: &Session, value: &Expr) {
    emit(s, || {
        let Expr::Call { args, .. } = value else {
            panic!("missing list transfer")
        };
        Action::Transfer(State::read(args, args.capacity()))
    });
}

mod check;
mod tests {
    use super::*;

    // A trusted identical write restores the ordinary VM grant. Neither
    // production selection nor the test companion is active on this route.
    fn reattest(s: &mut Session) {
        s.bind_core_vm_builtins(|s| {
            let spec = s
                .builtin_dispatch_spec_for_symbol(&Symbol::system("Extract"))
                .unwrap();
            s.register_builtin(spec);
        });
    }

    fn legacy_extract() -> Session {
        let mut s = Session::new();
        reattest(&mut s);
        s
    }

    mod calibration;
    mod identity;
    mod pilot;
    mod production;
    mod routes;
    mod tripwires;
}
