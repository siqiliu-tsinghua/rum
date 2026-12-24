//! Evidence for a completed failed selection belongs to one live VM
//! operand. Relative argument paths are stored inside out so rebuilding
//! a parent only appends one index. Nothing is stored in an expression.
use super::{Code, Frame, FrameRootTrace, FrameRootVisitor, Machine, Session, State};
use crate::runtime::vm::bytecode::Block;
use rum_core::Expr;

mod application;
pub(in crate::runtime::vm) mod collection;
mod discard;
mod harvest;
mod normalize;
pub(super) use normalize::inline_arguments;
mod binding;
mod control;
pub(in crate::runtime::vm) use control::{accept, forward_control, transfer};
mod dependencies;
pub(in crate::runtime::vm) use dependencies::guards;
mod producer;
#[cfg(test)]
mod tests;
pub(in crate::runtime::vm) use producer::Selection;
mod scope;
pub(super) use scope::Delivery;
mod calculation;
mod projection;
pub(in crate::runtime::vm) mod release;
mod structural;
pub(in crate::runtime::vm) use projection::first_step;
pub(super) use projection::{build, dispatch, logical, select};
pub(in crate::runtime::vm) mod pattern;
mod predicate;
mod traversal;
pub(super) use predicate::{feedback, reply, scan};
pub(super) use traversal::{begin_each, callback, feedback_arguments};
pub(in crate::runtime::vm) mod replacement;
mod replay;
pub(in crate::runtime::vm) use application::{
    HeldUpdate, child, prepare, save_result, take_result, to_scan, visit,
};
pub(in crate::runtime::vm) use binding::restore_arguments;
pub(super) use binding::{held, matched};
use dependencies::Proof;
pub(super) use replay::{forwarded, redirect, skip};

// A head is distinct from every valid zero-based argument index.
const HEAD: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq, Eq, rum_derive::FrameRootTrace)]
enum Place {
    Operand(usize),
    Local(usize, usize),
    Template(usize, Option<usize>),
    Head(usize),
    Result(usize),
    Pending(usize),
    Sown(usize, usize),
    Harvest(usize),
    Collection(usize),
    Transfer(usize),
    Caught(usize, usize),
    Scan(usize, usize),
    Report(usize, usize),
    Arguments(usize),
    Trial(usize, usize),
    Bound(usize, rum_core::Symbol),
    Guard(usize),
    Selection(usize),
    SelectionInputs(usize),
    Fallback(usize),
    Source(usize, Option<usize>),
    Held(usize, usize, usize),
}

#[derive(Clone, rum_derive::FrameRootTrace)]
struct Mark {
    place: Place,
    path: Vec<usize>,
    proof: Proof,
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Settled(Vec<Mark>, guards::Watches);

pub(in crate::runtime::vm) fn record(
    state: &mut Option<Box<State>>,
    s: &Session,
    depth: usize,
    slot: usize,
    value: &Expr,
) {
    let settled = state
        .get_or_insert_default()
        .settled
        .get_or_insert_default();
    let prior = guards::finish(&mut settled.1, s, depth).unwrap_or_default();
    let proof = Proof::read(s, value, &mut settled.0, depth, prior);
    if settled.0.is_empty() {
        settled.0.reserve_exact(1);
    }
    settled.0.push(Mark {
        place: Place::Operand(slot),
        path: Vec::new(),
        proof,
    });
}

fn marks(state: &mut Option<Box<State>>) -> Option<&mut Vec<Mark>> {
    Some(&mut state.as_deref_mut()?.settled.as_deref_mut()?.0)
}

impl Place {
    fn live(self, depth: usize, slots: usize) -> bool {
        match self {
            Self::Operand(i) => i < slots,
            Self::Transfer(_) => true,
            Self::Caught(d, _) | Self::Scan(d, _) => d <= depth,
            Self::Pending(d)
            | Self::Sown(d, _)
            | Self::Harvest(d)
            | Self::Collection(d)
            | Self::Head(d)
            | Self::Report(d, _)
            | Self::Result(d)
            | Self::Template(d, _)
            | Self::Local(d, _)
            | Self::Trial(d, _)
            | Self::Bound(d, _)
            | Self::Guard(d)
            | Self::Arguments(d)
            | Self::Selection(d)
            | Self::SelectionInputs(d)
            | Self::Fallback(d)
            | Self::Source(d, _)
            | Self::Held(d, ..) => d <= depth,
        }
    }
}

impl Settled {
    #[inline(never)]
    fn leave(&mut self, depth: usize) {
        self.0.retain(|m| m.place.live(depth, usize::MAX));
        guards::leave(&mut self.1, depth);
    }

    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        v.visit_vm_capacity(self.0.capacity(), size_of::<Mark>());
        guards::visit_capacity(&self.1, v);
        for mark in &self.0 {
            v.visit_vm_capacity(mark.path.capacity(), size_of::<usize>());
            mark.proof.visit_capacity(v);
        }
    }
}

#[inline]
pub(in crate::runtime::vm) fn discard(state: &mut Option<Box<State>>, from: usize) {
    if let Some(records) = marks(state) {
        discard_operands(records, from);
    }
}

#[inline(never)]
fn discard_operands(records: &mut Vec<Mark>, from: usize) {
    records.retain(|m| m.place.live(usize::MAX, from));
}

/// Map prepared argument positions, including a splice with zero or many
/// entries and List's removal of Nothing. No value is used as an origin.
pub(in crate::runtime::vm) fn pack(
    state: &mut Option<Box<State>>,
    from: usize,
    args: &[Expr],
    list: bool,
    splice: bool,
) {
    use crate::runtime::{is_system_symbol_name, sequence_items};
    let Some(records) = marks(state) else { return };
    let keep = |v: &&Expr| !list || !is_system_symbol_name(v, "Nothing");
    records.retain_mut(|m| {
        let Place::Operand(i) = m.place else {
            return true;
        };
        let Some(i) = i.checked_sub(from) else {
            return true;
        };
        let Some(item) = args.get(i) else {
            return false;
        };
        let mut index = i;
        if splice {
            index = args[..i]
                .iter()
                .map(|arg| {
                    sequence_items(arg).map_or_else(
                        || usize::from(keep(&arg)),
                        |items| items.iter().filter(keep).count(),
                    )
                })
                .sum();
            if let Some(items) = sequence_items(item) {
                let Some(child) = m.path.pop().filter(|n| *n < items.len()) else {
                    return false;
                };
                index += items[..child].iter().filter(keep).count();
            }
        }
        m.path.push(index);
        m.place = Place::Operand(from);
        true
    });
}

pub(super) fn pending(state: &mut Option<Box<State>>, depth: usize, slot: usize) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Pending(depth) {
                m.place = Place::Operand(slot);
            }
        }
    }
}

pub(super) fn local(state: &mut Option<Box<State>>, depth: usize, index: usize, out: usize) {
    let Some(records) = marks(state) else { return };
    for i in 0..records.len() {
        if records[i].place == Place::Local(depth, index) {
            let mut m = records[i].clone();
            m.place = Place::Operand(out);
            records.push(m);
        }
    }
}

impl Machine {
    pub(super) fn bind_result(&mut self, depth: usize, first: usize, base: usize) {
        let Some(records) = marks(&mut self.state) else {
            return;
        };
        records.retain_mut(|m| {
            let Place::Operand(i) = m.place else {
                return true;
            };
            if i < base {
                return true;
            }
            if i < first {
                if self.frames.len() > depth {
                    if !matches!(self.frames.last(), Some(Frame::Reconstruct(_))) {
                        return false;
                    }
                    m.place = Place::Arguments(self.frames.len());
                } else if !matches!(self.values.get(base), Some(Expr::Call { .. })) {
                    return false;
                }
                m.path.push(HEAD);
                return true;
            }
            if self.frames.len() > depth {
                match self.frames.last() {
                    Some(Frame::Code(code))
                        if code.base == base && i - first < code.locals.len() =>
                    {
                        m.place = Place::Local(self.frames.len(), i - first);
                    }
                    Some(Frame::Reconstruct(_)) => {
                        m.path.push(i - first);
                        m.place = Place::Arguments(self.frames.len());
                    }
                    _ => return false,
                }
            } else if matches!(self.values.get(base), Some(Expr::Call { .. })) {
                m.path.push(i - first);
                m.place = Place::Operand(base);
            } else {
                return false;
            }
            true
        });
    }

    pub(in crate::runtime::vm) fn forget_frame(&mut self, depth: usize) {
        if let Some(settled) = self.state.as_mut().and_then(|st| st.settled.as_mut()) {
            settled.leave(depth - 1);
        }
    }

    pub(super) fn release_spent(&mut self) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        if let Some(settled) = &mut state.settled {
            settled.0.retain(|m| {
                !matches!(m.place, Place::Transfer(_))
                    && m.place.live(self.frames.len(), self.values.len())
            });
            guards::leave(&mut settled.1, self.frames.len());
            if !settled.0.is_empty() || !settled.1.is_empty() {
                return false;
            }
            state.settled = None;
            if state.returns.is_empty()
                && state.meter.is_none()
                && state.profile.is_none()
                && state.displaced.is_none()
            {
                self.state = None;
            }
        }
        true
    }
}
