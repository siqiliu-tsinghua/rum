//! A control transfer can deliver an operand through a catcher, with
//! optional guest work to select the catcher and run a handler. No data
//! travels inside EvalError. Unaccepted transfers die before another turn.
use super::*;
use crate::runtime::vm::scope::{Next, Phase};

pub(in crate::runtime::vm) fn transfer(state: &mut Option<Box<State>>, slot: usize) {
    let Some(records) = marks(state) else {
        return;
    };
    for m in records {
        if let Place::Operand(i) = m.place {
            if let Some(index) = i.checked_sub(slot) {
                m.place = Place::Transfer(index);
            }
        }
    }
}

pub(in crate::runtime::vm) fn accept(state: &mut Option<Box<State>>, slot: usize) {
    let Some(records) = marks(state) else {
        return;
    };
    records.retain_mut(|m| {
        if let Place::Transfer(index) = m.place {
            m.place = Place::Operand(slot);
            return index == 0;
        }
        true
    });
}

pub(in crate::runtime::vm) fn restore(state: &mut Option<Box<State>>, depth: usize) {
    let Some(records) = marks(state) else {
        return;
    };
    for m in records {
        if let Place::Caught(d, i) = m.place {
            if d == depth {
                m.place = Place::Transfer(i);
            }
        }
    }
}

pub(in crate::runtime::vm) fn forward_control(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    next: &Next,
) {
    match next {
        Next::Return(_) => accept(state, slot),
        Next::Eval(_, phase) => {
            let Some(records) = marks(state) else {
                return;
            };
            for m in records {
                if let Place::Transfer(index) = m.place {
                    match phase {
                        Phase::CatchForm(..) | Phase::CatchMatch(..) | Phase::CleanupFinish(..) => {
                            m.place = Place::Caught(depth, index);
                        }
                        Phase::Tail => {
                            m.place = Place::Operand(slot);
                            m.path.push(index);
                        }
                        _ => (),
                    }
                }
            }
        }
        _ => (),
    }
}
