//! Move one demand, callback or yielded element at a time through the flat
//! descriptor machine. The awaiting stage owns the sole callback return slot.
use super::state::{
    AwaitCursor, DriveCursor, PullContext, PullMachine, PullSource, PullStage, SavedPullLimits,
};
use super::*;
use rum_core::Symbol;
use rum_runtime::kernel_api::vm_reconstruct::library::{Cursor, Next, Result as Transition};

mod bounds;

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> Transition {
    if name.is_system_name("LazyTable") {
        return bounds::Bounds::prepare(s, args);
    }
    let head = Expr::Atom(rum_core::Atom::Symbol(name));
    let budget = match (name.name(), args.as_ref()) {
        ("Normal", [list]) if is_lazy_list(list) => PullBudget::UntilExhausted,
        ("First", [list] | [list, _]) if is_lazy_list(list) => {
            return begin_realization::<true>(s, head, args, PullBudget::AtMost(1));
        }
        ("Take", [list, ..]) if is_lazy_list(list) => {
            match crate::structure_ops::vm_lazy_take_limit(s, &args) {
                Ok(n) => PullBudget::AtMost(n),
                Err(residual) => return Ok(Next::Done(residual)),
            }
        }
        ("Take", _) => return crate::structure_ops::eval_take(s, &head, &args).map(Next::Done),
        ("Normal", _) => {
            return crate::associations::basic::eval_normal(s, &head, &args).map(Next::Done);
        }
        ("First", _) => return Ok(Next::Done(crate::structure_ops::first_ready(s, &args))),
        _ => {
            return Err(EvalError::VmError(format!(
                "unsupported lazy consumer {name}"
            )));
        }
    };
    begin_realization::<false>(s, head, args, budget)
}

fn begin_realization<const FIRST: bool>(
    s: &mut Session,
    head: Expr,
    args: SharedArgs,
    budget: PullBudget,
) -> Transition {
    let Some(machine) =
        lazy_list_descriptor(&args[0]).and_then(descriptor::machine_from_descriptor)
    else {
        let residual = Expr::call_with_shared_args(head, args);
        return Ok(Next::Done(if FIRST {
            s.failed_selection(residual)
        } else {
            residual
        }));
    };
    Ok(Next::Run(Box::new(Realize::<FIRST> {
        machine,
        default: if FIRST { args.get(1).cloned() } else { None },
        budget,
        limits: PullContext::new(s).limits,
        items: Vec::new(),
        position: Position::Down(0),
    })))
}

#[derive(FrameRootTrace)]
enum Position {
    Down(usize),
    Up(usize, Expr),
    Await(AwaitCursor),
}

#[derive(FrameRootTrace)]
struct Realize<const FIRST: bool> {
    machine: PullMachine,
    default: Option<Expr>,
    budget: PullBudget,
    limits: SavedPullLimits,
    items: Vec<Expr>,
    position: Position,
}

impl<const FIRST: bool> Realize<FIRST> {
    fn finish(self, s: &mut Session) -> Transition {
        let empty = self.items.is_empty();
        let list = Expr::call(system_expr("List"), self.items);
        if FIRST {
            let result = match self.default {
                Some(default) => {
                    if empty {
                        s.first_default_selected();
                    }
                    crate::structure_ops::first_ready(s, &[list, default])
                }
                None => crate::structure_ops::first_ready(s, &[list]),
            };
            return Ok(Next::Done(result));
        }
        Ok(Next::Done(list))
    }

    fn down(mut self: Box<Self>, s: &mut Session, at: usize) -> Transition {
        if let Some(stage) = self.machine.stages.get_mut(at) {
            match stage {
                PullStage::Take { remaining } if *remaining == 0 => return self.finish(s),
                PullStage::Take { remaining } => *remaining -= 1,
                PullStage::FoldList {
                    accumulator,
                    emitted_init,
                    ..
                } if !*emitted_init => {
                    *emitted_init = true;
                    self.position = Position::Up(at, accumulator.clone());
                    return Ok(Next::Run(self));
                }
                _ => (),
            }
            self.position = Position::Down(at + 1);
        } else {
            let mut ctx = PullContext::restore(s, self.limits);
            if let PullSource::NestList { function, current } = &self.machine.source {
                ctx.charge_source_pull()?;
                self.limits = ctx.limits;
                let call = Expr::call(function.clone(), vec![current.clone()]);
                self.position = Position::Await(AwaitCursor::Nest {
                    yield_value: current.clone(),
                });
                return Ok(Next::Call(call, self));
            }
            // All remaining source variants advance without guest evaluation.
            let value = source::pull_source(&mut self.machine.source, s, &mut ctx)?;
            self.limits = ctx.limits;
            let Some(value) = value else {
                return self.finish(s);
            };
            self.position = Position::Up(at, value);
        }
        Ok(Next::Run(self))
    }

    fn up(
        mut self: Box<Self>,
        s: &mut Session,
        boundary: usize,
        value: Expr,
        saved: bool,
    ) -> Transition {
        let Some(stage) = boundary.checked_sub(1) else {
            if FIRST {
                s.first_item_selected(saved, false);
            }
            self.items.push(value);
            if self.budget.reached(self.items.len()) {
                return self.finish(s);
            }
            self.position = Position::Down(0);
            return Ok(Next::Run(self));
        };
        let (call, awaiting) = match &mut self.machine.stages[stage] {
            PullStage::Drop { remaining } if *remaining > 0 => {
                *remaining -= 1;
                self.position = Position::Down(boundary);
                return Ok(Next::Run(self));
            }
            PullStage::Take { .. } | PullStage::Drop { .. } => {
                if FIRST {
                    s.first_item_selected(saved, false);
                }
                self.position = Position::Up(stage, value);
                return Ok(Next::Run(self));
            }
            PullStage::Map { function } => (
                Expr::call(function.clone(), vec![value]),
                AwaitCursor::Map { stage },
            ),
            PullStage::Select { predicate } => (
                Expr::call(predicate.clone(), vec![value.clone()]),
                AwaitCursor::Select {
                    stage,
                    candidate: value,
                },
            ),
            PullStage::FoldList {
                function,
                accumulator,
                ..
            } => (
                Expr::call(function.clone(), vec![accumulator.clone(), value]),
                AwaitCursor::Fold { stage },
            ),
        };
        if FIRST {
            s.first_item_selected(saved, matches!(awaiting, AwaitCursor::Select { .. }));
        }
        self.position = Position::Await(awaiting);
        Ok(Next::Call(call, self))
    }
}

impl<const FIRST: bool> Cursor for Realize<FIRST> {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> Transition {
        if self.budget.reached(self.items.len()) {
            return self.finish(s);
        }
        let pos = std::mem::replace(&mut self.position, Position::Down(0));
        match (pos, answer) {
            (Position::Down(at), None) => self.down(s, at),
            (Position::Up(boundary, value), None) => self.up(s, boundary, value, true),
            (Position::Await(cursor), Some(value)) => {
                let ctx = PullContext::restore(s, self.limits);
                let saved = matches!(
                    cursor,
                    AwaitCursor::Select { .. } | AwaitCursor::Nest { .. }
                );
                match continuation::apply_answer(&mut self.machine, cursor, value, &ctx)? {
                    DriveCursor::Down { at } => self.down(s, at),
                    DriveCursor::Up {
                        boundary,
                        result: Some(value),
                    } => self.up(s, boundary, value, saved),
                    DriveCursor::Up { result: None, .. } => self.finish(s),
                }
            }
            _ => Err(EvalError::VmError(
                "invalid lazy callback return slot".into(),
            )),
        }
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.items.capacity(), size_of::<Expr>());
        v.visit_vm_capacity(self.machine.stages.capacity(), size_of::<PullStage>());
        match &self.machine.source {
            PullSource::Permutations { current, .. } => {
                v.visit_vm_capacity(current.capacity(), size_of::<Expr>())
            }
            PullSource::Subsets {
                elements, combo, ..
            } => {
                v.visit_vm_capacity(elements.capacity(), size_of::<Expr>());
                v.visit_vm_capacity(combo.capacity(), size_of::<usize>());
            }
            PullSource::Tuples {
                inner_lists,
                digits,
                ..
            } => {
                v.visit_vm_capacity(inner_lists.capacity(), size_of::<Expr>());
                v.visit_vm_capacity(digits.capacity(), size_of::<usize>());
            }
            PullSource::Range { current, step } => {
                for n in [
                    current.numerator(),
                    current.denominator(),
                    step.numerator(),
                    step.denominator(),
                ] {
                    v.visit_vm_capacity(
                        usize::try_from(n.bits().div_ceil(8)).unwrap_or(usize::MAX),
                        1,
                    );
                }
            }
            PullSource::NestList { .. } => (),
        }
    }
}
