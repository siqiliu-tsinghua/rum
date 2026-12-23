//! The position returned by a selecting operation is determined by its
//! inputs. No comparison against the answer can distinguish equal siblings.
use super::*;
use crate::runtime::is_system_symbol_name;
use rum_core::Symbol;

fn first(m: &mut Mark, args: &[Expr], i: usize) -> bool {
    let [v, ..] = args else {
        return false;
    };
    if args.len() > 2 {
        return false;
    }
    if let Expr::Call { head, args } = v {
        if is_system_symbol_name(head, "LazyList") {
            return false;
        }
        if !args.is_empty() {
            return i == 0
                && m.path.pop() == Some(0)
                && (!is_system_symbol_name(head, "Association") || m.path.pop() == Some(1));
        }
    }
    i == 1
}

fn part(records: &mut Vec<Mark>, index: usize, depth: usize, args: &[Expr]) {
    use crate::runtime::kernel_data::structure_data::{PartProjection, part_projection};
    let Some((mut value, selectors)) = args.split_first() else {
        return;
    };
    let mut rest = records[index].path.as_slice();
    let mut groups = Vec::new();
    for selector in selectors {
        let Expr::Call { head, args } = value else {
            return;
        };
        let Some((&child, tail)) = rest.split_last() else {
            return;
        };
        let component = if child == HEAD { 0 } else { child as isize + 1 };
        let Some(result) = part_projection(value, selector, component) else {
            return;
        };
        let association = child != HEAD && is_system_symbol_name(head, "Association");
        if let PartProjection::Group(slots) = result {
            groups.push((slots, association));
        }
        rest = tail;
        if child == HEAD {
            value = head;
            continue;
        }
        let Some(selected) = args.get(child) else {
            return;
        };
        if association {
            let Expr::Call { args, .. } = selected else {
                return;
            };
            let Some(rhs) = args.get(1) else { return };
            let Some((&1, tail)) = rest.split_last() else {
                return;
            };
            rest = tail;
            value = rhs;
        } else {
            value = selected;
        }
    }
    let mut output = records[index].clone();
    output.path.truncate(rest.len());
    output.place = Place::Selection(depth);
    let base = records.len();
    records.push(output);
    for (slots, association) in groups.into_iter().rev() {
        let Some((&first, more)) = slots.split_first() else {
            return;
        };
        for i in base..records.len() {
            if association {
                records[i].path.push(1);
            }
            for slot in more {
                let mut copy = records[i].clone();
                copy.path.push(*slot);
                records.push(copy);
            }
            records[i].path.push(first);
        }
    }
}

pub(in crate::runtime::vm) fn build(
    state: &mut Option<Box<State>>,
    depth: usize,
    from: usize,
    name: Symbol,
    args: &[Expr],
    slots: &[(crate::runtime::CallArgumentMode, bool)],
    sequence_hold: bool,
) {
    let Some(records) = marks(state) else { return };
    if name.is_system_name("ReleaseHold") && name.identity().is_none() {
        release::stage(
            records,
            Place::Arguments(depth + 1),
            from,
            args,
            slots,
            sequence_hold,
        );
        return;
    }
    if crate::runtime::release_wrapper(&name) {
        release::stage(
            records,
            Place::Operand(from),
            from,
            args,
            slots,
            sequence_hold,
        );
        return;
    }
    if name.is_system_name("Part") {
        for i in 0..records.len() {
            let Place::Operand(slot) = records[i].place else {
                continue;
            };
            let Some(index) = slot.checked_sub(from) else {
                continue;
            };
            if index == 0 {
                part(records, i, depth + 1, args);
            }
            records[i].path.push(index);
            records[i].place = Place::SelectionInputs(depth + 1);
        }
        return;
    }
    records.retain_mut(|m| {
        let Place::Operand(i) = m.place else {
            return true;
        };
        let Some(index) = i.checked_sub(from) else {
            return true;
        };
        if name.is_system_name("Evaluate") && args.len() == 1 {
            return index == 0;
        } else if !name.is_system()
            || matches!(
                name.name(),
                "Sequence" | "List" | "Condition" | "Unevaluated" | "Association"
            )
        {
            m.path.push(index);
            m.place = Place::Operand(from);
        } else if super::structural::project(m, index, name, args).is_some() {
            m.place = Place::Operand(from);
        } else {
            return false;
        }
        true
    });
}

pub(in crate::runtime::vm) fn dispatch(
    state: &mut Option<Box<State>>,
    depth: usize,
    from: usize,
    name: Symbol,
    args: &[Expr],
) {
    let Some(records) = marks(state) else { return };
    records.retain_mut(|m| {
        let Place::Operand(i) = m.place else {
            return true;
        };
        let Some(index) = i.checked_sub(from) else {
            return true;
        };
        match name.name() {
            "Replace" | "ReplaceAll" | "ReplaceRepeated" | "ReplaceAllUnheld" if index < 2 => {
                m.place = Place::Arguments(depth + 1);
                m.path.push(index);
            }
            "Cases" | "Count" | "Position" if index == 0 => {
                m.place = Place::Arguments(depth + 1);
                m.path.push(0);
            }
            "Sow" if args.len() <= 2 => m.place = Place::Sown(depth + 1, index),
            "Return" if index == 0 && args.len() == 1 => m.place = Place::Transfer(0),
            "First" if args.len() > 2 => {
                m.path.push(index);
                m.place = Place::SelectionInputs(depth + 1);
            }
            "First" if first(m, args, index) => m.place = Place::Selection(depth + 1),
            "First" if index == 0 && args.len() == 1 && matches!(m.proof, Proof::Condition(_)) => {
                m.path.push(index);
                m.place = Place::SelectionInputs(depth + 1);
            }
            "First" | "Check" if index == 1 => m.place = Place::Fallback(depth + 1),
            "Quiet" | "Check" | "ConfirmQuiet" | "EvaluationData" | "Enclose" | "Catch"
            | "Timing" | "AbsoluteTiming" | "WithCleanup" | "Reap"
                if index == 0 =>
            {
                ()
            }
            "Map" if index == 1 && args.len() == 2 => {
                let Some(element) = m.path.pop() else {
                    return false;
                };
                if element != HEAD {
                    m.path.push(0);
                }
                m.path.push(element);
                m.place = Place::Operand(from);
            }
            "Scan" if index == 1 && args.len() == 2 => {
                let Some(element) = m.path.pop().filter(|i| *i != HEAD) else {
                    return false;
                };
                m.place = Place::Scan(depth + 1, element);
            }
            "With" | "Module" | "Block" if args.len() == 2 => {
                let target = match index {
                    0 => {
                        let Some(binding) = m.path.pop() else {
                            return false;
                        };
                        if m.path.pop() != Some(1) {
                            return false;
                        }
                        Some(binding)
                    }
                    1 => None,
                    _ => return false,
                };
                m.place = Place::Template(depth + 1, target);
            }
            "Table" | "Do" | "Sum" | "Product" if index == 0 && args.len() == 2 => {
                m.place = Place::Template(depth + 1, None);
            }
            "Association" => {
                m.place = Place::Operand(from);
                m.path.push(index);
            }
            _ if super::structural::project(m, index, name, args).is_some() => {
                m.place = Place::Operand(from)
            }
            _ => return false,
        }
        true
    });
}

pub(in crate::runtime::vm) fn select(state: &mut Option<Box<State>>, depth: usize, slot: usize) {
    let Some(records) = marks(state) else { return };
    resolve(records, depth, slot);
}

pub(super) fn resolve(records: &mut Vec<Mark>, depth: usize, slot: usize) {
    let failed = records.iter().any(|m| {
        m.place == Place::Operand(slot)
            && m.path.is_empty()
            && matches!(m.proof, Proof::Selection(_))
    });
    records.retain_mut(|m| {
        if m.place == Place::SelectionInputs(depth) {
            m.place = Place::Operand(slot);
            return failed;
        }
        if m.place == Place::Selection(depth) {
            m.place = Place::Operand(slot);
            return !failed;
        }
        true
    });
}

/// A First callback can consume a reply, keep the earlier candidate while
/// testing it, or select its fallback. Replies and candidates never share a
/// position, even if they have the same spelling.
pub(in crate::runtime::vm) fn first_step(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
    source: Selection,
    next: &crate::runtime::vm::reconstruct::library::Next,
) {
    use crate::runtime::vm::reconstruct::library::Next;
    let Some(records) = marks(state) else {
        return;
    };
    let reply = Place::Operand(slot);
    let saved = Place::Result(depth);
    let fallback = Place::Fallback(depth);
    for i in 0..records.len() {
        let from = records[i].place;
        if from == fallback {
            if source == Selection::Default && matches!(next, Next::Done(_)) {
                records[i].place = Place::Selection(depth);
            }
        } else if from == reply || from == saved {
            // Retire both inputs. Only a specifically forwarded candidate
            // can enter the next child, parked pull, or final answer.
            records[i].place = Place::Pending(depth);
            let candidate = match source {
                Selection::Reply | Selection::TestReply => reply,
                Selection::Saved | Selection::TestSaved => saved,
                _ => continue,
            };
            if from == candidate {
                match next {
                    Next::Done(_) => records[i].place = Place::Selection(depth),
                    Next::Run(_) => records[i].place = saved,
                    Next::Call(Expr::Call { args, .. }, _) if !args.is_empty() => {
                        if matches!(source, Selection::TestReply | Selection::TestSaved) {
                            let mut copy = records[i].clone();
                            copy.place = saved;
                            records.push(copy);
                        }
                        records[i].place = reply;
                        records[i].path.push(args.len() - 1);
                    }
                    _ => (),
                }
            }
        }
    }
    records.retain(|m| m.place != Place::Pending(depth));
}

/// Rebuild the non-Boolean operands in the same order as Logic::finish.
/// The single residual loses its parent unless the operation negates it.
pub(in crate::runtime::vm) fn logical(
    state: &mut Option<Box<State>>,
    slot: usize,
    operands: &[Expr],
    logic: crate::runtime::vm::control::Logic,
) {
    let Some(records) = marks(state) else {
        return;
    };
    let (name, negate) = logic.residual_shape();
    let width = |expr: &Expr| match expr {
        Expr::Call { head, args } if !negate && is_system_symbol_name(head, name.name()) => {
            (args.len(), true)
        }
        v if crate::runtime::truthiness_symbol(v).is_some() => (0, false),
        _ => (1, false),
    };
    let total = operands.iter().map(|v| width(v).0).sum::<usize>();
    records.retain_mut(|m| {
        let Place::Operand(from) = m.place else {
            return true;
        };
        let Some(index) = from.checked_sub(slot) else {
            return true;
        };
        let Some(operand) = operands.get(index) else {
            return false;
        };
        let (len, flatten) = width(operand);
        if len == 0 {
            return false;
        }
        let child = if flatten {
            let Some(i) = m.path.pop().filter(|i| *i < len) else {
                return false;
            };
            i
        } else {
            0
        };
        if total > 1 || negate {
            m.path
                .push(child + operands[..index].iter().map(|v| width(v).0).sum::<usize>());
        }
        m.place = Place::Operand(slot);
        true
    });
}
