//! A prepared call separates its head, raw syntax and actual arguments.
//! Keep those positions apart while the cursor borrows the operand stack.
use super::binding::{Binder, project};
use super::*;
use crate::runtime::vm::control::Held;
use crate::runtime::{FunctionSpec, is_system_symbol_name, parse_function};

fn move_place(state: &mut Option<Box<State>>, from: Place, to: Place) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == from {
                m.place = to;
            }
        }
    }
}

pub(in crate::runtime::vm) fn to_scan(state: &mut Option<Box<State>>, depth: usize, slot: usize) {
    move_place(state, Place::Operand(slot), Place::Arguments(depth));
}

pub(in crate::runtime::vm) fn prepare(
    state: &mut Option<Box<State>>,
    depth: usize,
    pc: usize,
    source: &Held,
    slot: usize,
) {
    move_place(state, Place::Operand(slot), Place::Head(depth + 1));
    held(state, depth, pc, source, slot);
    if let Some(records) = marks(state) {
        // The resolved head is already in its own slot.
        records.retain(|m| m.place != Place::Operand(slot) || m.path.last() != Some(&HEAD));
    }
    to_scan(state, depth + 1, slot);
}

pub(in crate::runtime::vm) fn visit(
    state: &mut Option<Box<State>>,
    depth: usize,
    child: usize,
    slot: usize,
) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Arguments(depth) && m.path.last() == Some(&child) {
                m.path.pop();
                m.place = Place::Operand(slot);
            }
        }
    }
}

pub(in crate::runtime::vm) fn child(state: &mut Option<Box<State>>, slot: usize, index: usize) {
    if let Some(records) = marks(state) {
        for m in records {
            if m.place == Place::Operand(slot) {
                m.path.push(index);
            }
        }
    }
}

pub(in crate::runtime::vm) fn save_result(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
) {
    move_place(state, Place::Operand(slot), Place::Result(depth));
}

pub(in crate::runtime::vm) fn take_result(
    state: &mut Option<Box<State>>,
    depth: usize,
    slot: usize,
) {
    move_place(state, Place::Result(depth), Place::Operand(slot));
}

fn lookup(m: &mut Mark, mut value: &Expr, keys: &[Expr]) -> bool {
    for key in keys {
        let Expr::Call { head, args } = value else {
            return false;
        };
        if !is_system_symbol_name(head, "Association") {
            return false;
        }
        let Some((selected, rhs)) = args.iter().enumerate().find_map(|(index, rule)| {
            let Expr::Call { args, .. } = rule else {
                return None;
            };
            let [lhs, rhs] = args.as_ref() else {
                return None;
            };
            (lhs == key).then_some((index, rhs))
        }) else {
            return false;
        };
        if m.path.pop() != Some(selected) || m.path.pop() != Some(1) {
            return false;
        }
        value = rhs;
    }
    true
}

impl Machine {
    pub(in crate::runtime::vm) fn forward_application(
        &mut self,
        depth: usize,
        slot: usize,
        call: Expr,
    ) {
        guards::requested(&mut self.state, depth, &call);
        if matches!(self.frames.get(depth - 1), Some(Frame::Reconstruct(_))) {
            to_scan(&mut self.state, depth, slot);
            return;
        }
        let Expr::Call { head, args } = &call else {
            return;
        };
        let Some(records) = marks(&mut self.state) else {
            return;
        };
        if matches!(head.as_ref(), Expr::Call{head,..} if is_system_symbol_name(head,"Association"))
        {
            records.retain_mut(|m| {
                if m.place == Place::Head(depth) {
                    m.place = Place::Operand(slot);
                    lookup(m, head, args)
                } else {
                    m.place != Place::Operand(slot)
                }
            });
        } else if self.frames.len() >= depth {
            if let Some(spec) = parse_function(head) {
                let body_pos = usize::from(matches!(spec, FunctionSpec::Explicit { .. }));
                for m in records.iter_mut().filter(|m| m.place == Place::Head(depth)) {
                    if m.path.pop() == Some(body_pos) {
                        m.place = Place::Result(depth);
                    }
                }
                for idx in 0..records.len() {
                    if records[idx].place != Place::Operand(slot) {
                        continue;
                    }
                    records[idx].place = Place::Arguments(depth);
                    let Some(&child) = records[idx].path.last() else {
                        continue;
                    };
                    let (binder, body) = match &spec {
                        FunctionSpec::SlotBased { body, .. } => (Binder::Slot(child + 1), body),
                        FunctionSpec::Explicit { params, body, .. } => {
                            let Some(name) = params.get(child) else {
                                continue;
                            };
                            (Binder::Name(*name), body)
                        }
                    };
                    project(
                        records,
                        idx,
                        records[idx].path.len() - 1,
                        binder,
                        body,
                        slot,
                    );
                }
                for m in records
                    .iter_mut()
                    .filter(|m| m.place == Place::Result(depth))
                {
                    m.place = Place::Operand(slot);
                }
            }
        } else if matches!(self.values.get(slot), Some(Expr::Call { .. })) {
            for m in records.iter_mut().filter(|m| m.place == Place::Head(depth)) {
                m.place = Place::Operand(slot);
                m.path.push(HEAD);
            }
        }
        records.retain(|m| !matches!(m.place, Place::Head(d) | Place::Arguments(d) if d == depth));
        if self.frames.len() >= depth {
            self.settle_operands();
        }
    }
}

/// A held Part update can return its operand on refusal, the previous
/// selection on postfix writes, or the update itself. Carry completion
/// marks with the source occurrence, never by matching the result value.
pub(in crate::runtime::vm) struct HeldUpdate<'a> {
    records: &'a mut Vec<Mark>,
    depth: usize,
}

impl<'a> HeldUpdate<'a> {
    pub(in crate::runtime::vm) fn new(
        state: &'a mut Option<Box<State>>,
        depth: usize,
        slot: usize,
    ) -> Option<Self> {
        let records = marks(state)?;
        if !records
            .iter()
            .any(|m| m.place == Place::Result(depth) || m.place == Place::Operand(slot))
        {
            return None;
        }
        Some(Self { records, depth })
    }

    pub(in crate::runtime::vm) fn evaluate(self, slot: usize, operation: &str, update: &Expr) {
        let records = self.records;
        let Expr::Call { args, .. } = update else {
            return;
        };
        for i in 0..records.len() {
            let mark = &mut records[i];
            if mark.place == Place::Result(self.depth) {
                // Retain the RHS for a possible refusal after guest work.
                let mut copy = mark.clone();
                copy.place = Place::Operand(slot);
                copy.path.push(match operation {
                    "ApplyTo" => HEAD,
                    "AppendTo" => args.len().saturating_sub(1),
                    "PrependTo" => 0,
                    _ => 1,
                });
                records.push(copy);
            } else if mark.place == Place::Operand(slot) {
                // Only a delayed read can leave a completed operand here.
                match operation {
                    "Increment" | "Decrement" => {
                        let mut old = mark.clone();
                        old.place = Place::Result(self.depth);
                        mark.path.push(0);
                        records.push(old);
                    }
                    "PrependTo" => {
                        if let Some(index) = mark.path.last_mut() {
                            if *index != HEAD {
                                *index += 1;
                            }
                        }
                    }
                    _ => (),
                }
            }
        }
    }

    pub(in crate::runtime::vm) fn finish(self, slot: usize, saved: bool) {
        let discard = if saved {
            Place::Operand(slot)
        } else {
            Place::Result(self.depth)
        };
        self.records.retain(|m| m.place != discard);
    }
}
