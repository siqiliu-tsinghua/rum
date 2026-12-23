//! Compiled Map, Scan and Fold keep the input cursor and any completed
//! prefix in different places. A full application re-prepares its inputs.
//! A compiled callback reads an evaluated element directly from locals.
use super::*;
use crate::runtime::vm::bytecode::Traversal;

pub(in crate::runtime::vm::machine) fn begin_each(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    pc: usize,
    admitted: bool,
) {
    if let Some(records) = marks(state) {
        records.retain_mut(|mark| {
            let Place::Held(d, at, keep) = mark.place else {
                return true;
            };
            if d + 1 != depth || at != pc {
                return true;
            }
            mark.path.truncate(keep);
            mark.place = Place::Template(depth, None);
            admitted
        });
    }
    if admitted {
        to_scan(state, depth, slot);
    } else {
        discard(state, slot.saturating_sub(1));
    }
}

pub(in crate::runtime::vm::machine) fn feedback_arguments(
    state: &mut Option<Box<State>>,
    depth: usize,
    base: usize,
    arity: usize,
    frame: Option<&Frame>,
) {
    let Some(records) = marks(state) else { return };
    records.retain_mut(|m| {
        let Place::Operand(i) = m.place else {
            return true;
        };
        let Some(index) = i.checked_sub(base) else {
            return true;
        };
        if matches!(frame, Some(Frame::Each(_))) && arity == 3 {
            match index {
                1 => m.place = Place::Operand(base),
                2 => m.place = Place::Arguments(depth),
                _ => return false,
            }
        } else if let Some(Frame::Feedback(f)) = frame {
            if !matches!(
                f.name.name(),
                "Select"
                    | "SelectFirst"
                    | "SelectPositions"
                    | "TakeWhile"
                    | "LengthWhile"
                    | "AllTrue"
                    | "AnyTrue"
                    | "NoneTrue"
                    | "Fold"
                    | "FoldList"
            ) {
                return false;
            }
            m.place = Place::Arguments(depth);
            m.path.push(index);
        } else {
            return false;
        }
        true
    });
}

pub(in crate::runtime::vm::machine) fn callback(
    state: &mut Option<Box<State>>,
    depth: usize,
    each: &crate::runtime::vm::frames::Each,
    slot: usize,
    more: bool,
) {
    let Some(records) = marks(state) else { return };
    let (mode, base, next, applied) = each.positions();
    let inputs = Place::Arguments(depth);
    if !more {
        records.retain_mut(|m| {
            if let Place::Operand(i) = m.place {
                if let Some(index) = i.checked_sub(base) {
                    match mode {
                        Traversal::Map => {
                            m.place = Place::Operand(base);
                            m.path.push(index);
                        }
                        Traversal::Scan => return false,
                        Traversal::Fold => (),
                    }
                }
            }
            m.place != inputs
        });
        return;
    }
    let captures = each.captures.len();
    if !applied {
        for i in 0..records.len() {
            if let Place::Local(d, j) = records[i].place {
                if d + 1 == depth && j < captures {
                    let mut copy = records[i].clone();
                    copy.place = Place::Local(depth + 1, j);
                    records.push(copy);
                }
            }
        }
    }
    records.retain_mut(|m| {
        let param = match m.place {
            p if p == inputs && m.path.last() == next.checked_sub(1).as_ref() => {
                m.path.pop();
                usize::from(mode == Traversal::Fold)
            }
            Place::Operand(i) if i == base && mode == Traversal::Fold => 0,
            Place::Operand(i) if i == base && mode == Traversal::Scan => return false,
            _ => return true,
        };
        if applied {
            m.place = Place::Operand(slot);
            m.path.push(param);
        } else {
            m.place = Place::Local(depth + 1, captures + param);
        }
        true
    });
    for i in 0..records.len() {
        if records[i].place == Place::Template(depth, None) {
            let mut copy = records[i].clone();
            copy.place = Place::Operand(slot);
            if applied {
                copy.path.push(HEAD);
            } else {
                copy.path.pop();
            }
            records.push(copy);
        }
    }
}
