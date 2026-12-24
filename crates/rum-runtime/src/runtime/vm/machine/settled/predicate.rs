//! A predicate consumes a copy. The original item belongs to the
//! cursor until its decision and may be returned in a different position.
use super::*;
use crate::runtime::truthiness_symbol;
use crate::runtime::vm::feedback::{Cursor, Feedback, Step};

pub(in crate::runtime::vm::machine) fn scan(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
) {
    let Some(records) = marks(state) else {
        return;
    };
    for m in records {
        if let Place::Scan(d, remaining) = m.place {
            if d == depth {
                if remaining == 0 {
                    m.place = Place::Operand(slot);
                    m.path.push(0);
                } else {
                    m.place = Place::Scan(d, remaining - 1);
                }
            }
        }
    }
}

fn item(m: &Mark, depth: usize, arg: usize, index: usize) -> bool {
    m.place == Place::Arguments(depth) && m.path.ends_with(&[index, arg])
}

pub(in crate::runtime::vm::machine) fn reply(
    state: &mut Option<Box<State>>,
    depth: usize,
    f: &Feedback,
    values: &[Expr],
) {
    if !f.awaiting_answer {
        return;
    }
    let Cursor::Predicate(p) = &f.cursor else {
        if !matches!(f.cursor, Cursor::Tail) && !matches!(f.name.name(), "Fold" | "FoldList") {
            discard(state, f.base);
        }
        return;
    };
    discard(state, f.base);
    let Some(records) = marks(state) else {
        return;
    };
    if values.get(f.base).and_then(truthiness_symbol) != Some(true) {
        return;
    }
    for m in records {
        if item(m, depth, 0, p.index) {
            let dest = match f.name.name() {
                "SelectFirst" => None,
                "Select" => Some(p.selected.len()),
                "TakeWhile" => Some(p.index),
                _ => continue,
            };
            m.place = Place::Result(depth);
            m.path.truncate(m.path.len() - 2);
            m.path.extend(dest);
        }
    }
}

// Keep the predicate cursor temporaries out of the tracked VM turn frame.
#[inline(never)]
pub(in crate::runtime::vm::machine) fn feedback(
    state: &mut Option<Box<State>>,
    depth: usize,
    f: &Feedback,
    step: &Step,
) {
    let Some(records) = marks(state) else {
        return;
    };
    match (&f.cursor, step) {
        (Cursor::Predicate(p), Step::Evaluate(_))
            if f.args.len() == 2
                || matches!(f.name.name(), "Select" | "SelectFirst" | "SelectPositions") =>
        {
            for i in 0..records.len() {
                if item(&records[i], depth, 0, p.index) {
                    let mut copy = records[i].clone();
                    copy.path.truncate(copy.path.len() - 2);
                    copy.path.push(0);
                    copy.place = Place::Operand(f.base);
                    records.push(copy);
                }
            }
        }
        (Cursor::Predicate(p), Step::Return(_)) => {
            for m in records {
                if m.place == Place::Result(depth) {
                    m.place = Place::Operand(f.base);
                } else if m.place == Place::Arguments(depth) {
                    if f.name.is_system_name("SelectFirst")
                        && p.index == p.items.len()
                        && m.path.last() == Some(&2)
                    {
                        m.path.pop();
                        m.place = Place::Operand(f.base);
                    } else if p.unknown && p.index == p.items.len() {
                        m.place = Place::Operand(f.base);
                    }
                }
            }
        }
        (Cursor::Fold(fold), _) if matches!(f.name.name(), "Fold" | "FoldList") => {
            let last = match f.args.len() {
                2 => 1,
                3 => 2,
                _ => return,
            };
            let history = f.name.is_system_name("FoldList");
            let finished = matches!(step, Step::Return(_));
            let pos = fold.index.saturating_sub(usize::from(!finished));
            for i in 0..records.len() {
                let place = records[i].place;
                if place == Place::Arguments(depth) {
                    let m = &mut records[i];
                    if last == 2 && m.path.last() == Some(&1) {
                        m.path.pop();
                    } else if last == 1 && item(m, depth, 1, 0) {
                        m.path.truncate(m.path.len() - 2);
                    } else if !finished && item(m, depth, last, pos) {
                        m.path.truncate(m.path.len() - 2);
                        m.path.push(1);
                        m.place = Place::Operand(f.base);
                        continue;
                    } else {
                        continue;
                    }
                    m.place = Place::Operand(f.base);
                } else if place == Place::Result(depth) && finished {
                    records[i].place = Place::Operand(f.base);
                    continue;
                } else if place != Place::Operand(f.base) {
                    continue;
                }
                if history {
                    let mut entry = records[i].clone();
                    // With an implicit seed the first item already occupies index 0.
                    entry.path.push(pos.saturating_sub(usize::from(last == 1)));
                    if finished {
                        records[i] = entry;
                    } else {
                        entry.place = Place::Result(depth);
                        records.push(entry);
                    }
                }
                if !finished {
                    records[i].path.push(0);
                }
            }
        }
        _ => (),
    }
}
