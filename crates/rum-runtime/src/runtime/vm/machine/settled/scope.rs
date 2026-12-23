//! Move positions through the actual scope decision. A capture can
//! consume its input, project just the result, or return it within a
//! structured report. The held copy of the input never receives a mark.
use super::*;
use crate::runtime::is_system_symbol_name;
use crate::runtime::vm::scope::{Next, Phase};
use rum_core::Atom;

pub(in crate::runtime::vm) enum Delivery {
    Forward,
    Discard,
    Prefix(usize),
    Collect(usize),
    Check,
    Caught,
    Data,
    Input(usize),
    Report,
    Reap,
    Groups,
    Save,
    Restore,
}

fn property<'a>(value: &'a Expr, name: &str) -> Option<(usize, &'a Expr)> {
    let Expr::Call { head, args } = value else {
        return None;
    };
    if !is_system_symbol_name(head, "Association") {
        return None;
    }
    args.iter().enumerate().find_map(|(i, rule)| {
        let Expr::Call { head, args } = rule else {
            return None;
        };
        let [Expr::Atom(Atom::String(key)), rhs] = args.as_ref() else {
            return None;
        };
        (is_system_symbol_name(head, "Rule") && key == name).then_some((i, rhs))
    })
}

fn actual(m: &mut Mark, value: &Expr, index: usize) -> bool {
    let field = property(value, "TestResults");
    let Expr::Call { head, args } = field.map_or(value, |(_, v)| v) else {
        return false;
    };
    if !is_system_symbol_name(head, "List") {
        return false;
    }
    let Some((output, _)) = args
        .get(index)
        .and_then(|case| property(case, "ActualOutput"))
    else {
        return false;
    };
    m.path.extend([1, output, index]);
    if let Some((i, _)) = field {
        m.path.extend([1, i]);
    }
    true
}

impl Delivery {
    pub(in crate::runtime::vm) fn from_phase(phase: &Phase) -> Self {
        match phase {
            Phase::Message(name, ..) if name.is_system_name("Check") => Self::Check,
            Phase::CatchMatch(..) | Phase::CatchForm(..) => Self::Caught,
            Phase::CleanupPrimary(_) => Self::Save,
            Phase::CleanupFinish(_) => Self::Restore,
            Phase::Data(_, props, ..) => match props.as_deref() {
                Some(Expr::Atom(Atom::String(s))) if s == "Result" => Self::Forward,
                Some(Expr::Atom(Atom::Symbol(s))) if s.name() == "Result" => Self::Forward,
                None | Some(Expr::Call { .. }) => Self::Data,
                Some(v) if is_system_symbol_name(v, "All") => Self::Data,
                _ => Self::Discard,
            },
            Phase::Report(phase) => phase.input_index().map_or(Self::Report, Self::Input),
            Phase::Iterator(iter) if iter.awaiting_body() => iter
                .collected_position()
                .map_or(Self::Discard, Self::Collect),
            Phase::Bindings(_) => Self::Discard,
            Phase::Timing(..) => Self::Prefix(1),
            Phase::Reap => Self::Reap,
            Phase::ReapGroups(_) => Self::Groups,
            Phase::Sow(_) => Self::Discard,
            Phase::Loop(_)
            | Phase::Trial(..)
            | Phase::RestoredReference
            | Phase::OwnGuard(..)
            | Phase::Trace(..)
            | Phase::EmitMessage(..)
            | Phase::AssertTest(..)
            | Phase::AssertFunction(..) => Self::Discard,
            _ => Self::Forward,
        }
    }

    pub(in crate::runtime::vm) fn before(
        &self,
        state: &mut Option<Box<State>>,
        depth: usize,
        slot: usize,
        phase: &Phase,
    ) {
        if let Phase::Bindings(bindings) = phase {
            if let Some(records) =
                marks(state).filter(|v| v.iter().any(|m| m.place == Place::Operand(slot)))
            {
                bindings.substitutions(|name, at, template| {
                    binding::lexical(records, depth, slot, name, at, template)
                });
            }
        }
        if matches!(self, Self::Caught | Self::Restore) {
            super::control::restore(state, depth);
        }
    }

    pub(in crate::runtime::vm) fn resume(
        self,
        state: &mut Option<Box<State>>,
        depth: usize,
        slot: usize,
        next: &Next,
    ) {
        let Some(records) = marks(state) else {
            return;
        };
        let current = Place::Operand(slot);
        match (self, next) {
            (Self::Reap, Next::Return(_)) => {
                for m in records {
                    if m.place == current {
                        m.path.push(0);
                    } else if m.place == Place::Harvest(depth) {
                        m.place = current;
                        m.path.push(1);
                    }
                }
            }
            (Self::Reap, Next::Eval(_, Phase::ReapGroups(_))) => {
                for m in records {
                    if m.place == current {
                        m.path.push(0);
                        m.place = Place::Result(depth);
                    } else if m.place == Place::Harvest(depth) {
                        m.place = current;
                    }
                }
            }
            (Self::Groups, Next::Return(_)) => {
                child(state, slot, 1);
                take_result(state, depth, slot);
            }
            (Self::Caught, _) => {
                discard(state, slot);
                forward_control(state, depth, slot, next);
            }
            (Self::Forward | Self::Check, Next::Return(_)) => (),
            (Self::Prefix(i), Next::Return(_)) => {
                for m in records.iter_mut().filter(|m| m.place == current) {
                    m.path.push(i);
                }
            }
            (Self::Collect(index), _) => {
                child(state, slot, index);
                save_result(state, depth, slot);
                if !matches!(next, Next::IteratorBody(..)) {
                    take_result(state, depth, slot);
                }
            }
            (Self::Data, Next::Return(value)) => {
                let index = property(value, "Result").map(|(i, _)| i);
                records.retain_mut(|m| {
                    if m.place != current {
                        return true;
                    }
                    let Some(i) = index else {
                        return false;
                    };
                    m.path.extend([1, i]);
                    true
                });
            }
            (Self::Input(case), Next::Eval(_, Phase::Report(_))) => {
                // The comparator gets a copy. Keep the original until
                // the final rendered report, also across further tests.
                for i in 0..records.len() {
                    if records[i].place == current {
                        let mut saved = records[i].clone();
                        saved.place = Place::Report(depth, case);
                        records.push(saved);
                        records[i].path.push(0);
                    }
                }
            }
            (Self::Report, Next::Return(value)) => {
                records.retain_mut(|m| {
                    if let Place::Report(d, index) = m.place {
                        if d == depth {
                            m.place = current;
                            return actual(m, value, index);
                        }
                    }
                    m.place != current
                });
            }
            (Self::Check, Next::Eval(..)) => {
                records.retain_mut(|m| {
                    if m.place == current {
                        return false;
                    }
                    if m.place == Place::Fallback(depth) {
                        m.place = current;
                    }
                    true
                });
            }
            (Self::Save, Next::Eval(..)) => save_result(state, depth, slot),
            (Self::Restore, Next::Return(_)) => {
                discard(state, slot);
                take_result(state, depth, slot);
            }
            _ => discard(state, slot),
        }
        if let Some(records) = marks(state) {
            records.retain(|m| m.place != Place::Fallback(depth));
        }
    }
}

impl Machine {
    /// The scope can skip trivial initializers. Use the cursor which
    /// actually received the next child. An iterator keeps its input
    /// template until the last trip, unlike a With initializer.
    pub(in crate::runtime::vm::machine) fn settle_scope(&mut self, depth: usize) {
        if matches!(self.frames.get(depth - 1), Some(Frame::Library(_))) {
            // A projected cursor result (e.g. ordinary Take) has no
            // operand until the cursor returns. Keep it off reply slots.
            if let Some(records) = marks(&mut self.state) {
                for m in records {
                    if m.place == Place::Operand(self.values.len()) {
                        m.place = Place::Selection(depth);
                    }
                }
            }
            return;
        }
        if let Some(Frame::Scope(scope)) = self.frames.get(depth - 1) {
            let template = match &scope.phase {
                Phase::Iterator(iter) if iter.awaiting_body() => Some((None, true)),
                Phase::Bindings(b) => b.initializer().map(|i| (Some(i), false)),
                Phase::Bound(_) => Some((None, false)),
                _ => None,
            };
            if let Some((position, repeat)) = template {
                if let Some(records) = marks(&mut self.state) {
                    for i in 0..records.len() {
                        if records[i].place == Place::Template(depth, position) {
                            if repeat {
                                records.push(records[i].clone());
                            }
                            records[i].place = Place::Operand(self.values.len());
                        }
                    }
                }
            }
        }
        self.settle_operands();
    }
}
