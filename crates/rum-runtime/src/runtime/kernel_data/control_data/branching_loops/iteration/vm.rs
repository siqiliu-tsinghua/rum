//! Iterator state at a VM child boundary. Nested iterators re-enter the same
//! builtin with the remaining descriptors while the outer binding is live.
use super::*;
use crate::runtime::kernel_api::AbandonmentContext;
use crate::runtime::vm::bytecode::BodyBlock;
use crate::runtime::vm::scope::{Next, Phase, Retirement};
use std::ops::ControlFlow;

#[derive(Clone, FrameRootTrace)]
pub(in crate::runtime) enum Binding {
    Dynamic(Symbol, usize),
    Saved(Symbol, Arc<BlockSymbolState>),
}

impl Binding {
    fn enter(s: &mut Session, symbol: Symbol, value: Expr) -> Self {
        if s.dynamic_scope_symbol_state_is_clean(&symbol) {
            return Self::Dynamic(
                symbol,
                s.push_dynamic_own_value_binding(symbol, Some(value)),
            );
        }
        let saved = s.capture_loop_iterator_symbol_state(&symbol);
        s.install_loop_iterator_symbol_value(&symbol, value, &saved);
        Self::Saved(symbol, Arc::new(saved))
    }

    pub(in crate::runtime) fn abandon(&self, c: &mut AbandonmentContext<'_>) {
        match self {
            Self::Dynamic(symbol, depth) => c.restore_loop_iterator_dynamic_scope(*symbol, *depth),
            Self::Saved(symbol, saved) => c.restore_loop_iterator_scope(*symbol, (**saved).clone()),
        }
    }

    fn leave(self, s: &mut Session) {
        match self {
            Self::Dynamic(symbol, depth) => s.abandon_loop_iterator_dynamic_scope(symbol, depth),
            Self::Saved(symbol, saved) => {
                s.abandon_loop_iterator_scope(symbol, Arc::unwrap_or_clone(saved))
            }
        }
    }

    fn rebind_clean(&mut self, s: &mut Session, symbol: Symbol, value: Expr) -> bool {
        match self {
            Self::Dynamic(bound, depth)
                if *bound == symbol && s.dynamic_scope_symbol_state_is_clean(&symbol) =>
            {
                s.replace_dynamic_own_value_binding(symbol, *depth, value)
            }
            _ => false,
        }
    }
}

#[derive(FrameRootTrace)]
enum Pending {
    Bounds(SharedArgs),
    Body {
        body: Expr,
        spec: DoSpec,
        next: usize,
        collected: Vec<Expr>,
    },
    Aggregate,
}

#[derive(FrameRootTrace)]
pub(in crate::runtime) struct Iteration {
    name: Symbol,
    parent_budget: (usize, u8),
    binding: Option<Binding>,
    pub(in crate::runtime) block: Option<Box<BodyBlock>>,
    pending: Pending,
}

type Action = ControlFlow<Expr, Expr>;

impl Iteration {
    pub(in crate::runtime) fn start(
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
    ) -> Result<Next, EvalError> {
        let iter = name.name();
        if args.len() < 2 {
            return Ok(Next::Return(s.invalid_call_with_message(
                iter,
                &args,
                "argx",
                format!("expected at least 2 argument(s), got {}", args.len()),
            )));
        }
        let mut spec = args[1].clone();
        if let Expr::Call { head, args } = &spec {
            if is_system_symbol_name(head, "List")
                && args.first().is_some_and(|a| expr_as_symbol(a).is_some())
            {
                let mut fields = args.to_vec();
                fields[0] = Expr::call(system_expr("Hold"), vec![fields[0].clone()]);
                spec = Expr::call(system_expr("List"), fields);
            }
        }
        let state = Self {
            name,
            parent_budget: s.iteration_product_budget.get(),
            binding: None,
            block: None,
            pending: Pending::Bounds(args),
        };
        Ok(Next::Eval(spec, Phase::Iterator(Box::new(state))))
    }

    pub(in crate::runtime) fn retirement(&self) -> Retirement {
        Retirement::Iterator(self.parent_budget, self.binding.clone())
    }

    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        if self.block.is_some() {
            v.visit_vm_capacity(1, size_of::<BodyBlock>());
        }
        if let Some(Binding::Saved(_, _)) = &self.binding {
            v.visit_vm_capacity(1, size_of::<BlockSymbolState>());
        }
        if let Pending::Body {
            spec, collected, ..
        } = &self.pending
        {
            if let DoSpec::Iterator { values, .. } = spec {
                v.visit_vm_capacity(values.capacity(), size_of::<Expr>());
            }
            v.visit_vm_capacity(collected.capacity(), size_of::<Expr>());
        }
    }

    pub(in crate::runtime) fn resume(
        mut self: Box<Self>,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        if let Some(binding) = self.binding.take() {
            binding.leave(s);
        }
        match self.advance(s, result) {
            Ok(Action::Continue(child)) if self.awaiting_body() => {
                Ok(Next::IteratorBody(child, self))
            }
            Ok(Action::Continue(child)) => Ok(Next::Eval(child, Phase::Iterator(self))),
            Ok(Action::Break(value)) => {
                s.iteration_product_budget.set(self.parent_budget);
                Ok(Next::Return(value))
            }
            Err(error) => {
                s.iteration_product_budget.set(self.parent_budget);
                Err(error)
            }
        }
    }

    #[cfg(test)]
    pub(in crate::runtime) fn observation_head(&self) -> Symbol {
        self.name
    }

    pub(in crate::runtime) fn awaiting_body(&self) -> bool {
        matches!(self.pending, Pending::Body { .. })
    }

    /// True when an interior trip of a count-only `Do` may re-arm the literal
    /// scope the machine just delivered: no iterator binding was installed,
    /// no body block is owned, and the next body is the same atom the
    /// delivery turn validated.
    pub(in crate::runtime) fn rearmable_literal(&self, child: &Expr) -> bool {
        if self.binding.is_some() || self.block.is_some() || self.name.name() != "Do" {
            return false;
        }
        let Pending::Body {
            body,
            spec: DoSpec::Count(_),
            ..
        } = &self.pending
        else {
            return false;
        };
        matches!(child, Expr::Atom(_)) && child == body
    }

    /// Advance one interior counted-`Do` trip in place: the machine just
    /// delivered `child` as the body, the stored body is the same atom, and
    /// another trip is due. The shape check runs without touching the
    /// session, so named iterators and compiled bodies decline before the
    /// host admission is consulted; `advance_interior` then moves the index
    /// exactly as `advance` would. The last trip, named iterators and
    /// compound bodies keep the ordinary transitions.
    pub(in crate::runtime) fn interior_trip_due(&self, child: &Expr) -> bool {
        if !self.rearmable_literal(child) {
            return false;
        }
        let Pending::Body { spec, next, .. } = &self.pending else {
            return false;
        };
        *next < spec.iteration_count()
    }

    /// Advance the index of an interior trip that `interior_trip_due`
    /// admitted on the same turn.
    pub(in crate::runtime) fn advance_interior(&mut self) {
        if let Pending::Body { next, .. } = &mut self.pending {
            *next += 1;
        }
    }

    /// True when an interior trip of a named `Do` may keep its hosted scope:
    /// a binding is installed, no compiled block is owned, the delivered atom
    /// is the stored body and another iterator value is due.
    pub(in crate::runtime) fn named_trip_due(&self, child: &Expr) -> bool {
        if !matches!(child, Expr::Atom(_)) {
            return false;
        }
        if self.name.name() != "Do" || self.block.is_some() || self.binding.is_none() {
            return false;
        }
        let Pending::Body {
            body, spec, next, ..
        } = &self.pending
        else {
            return false;
        };
        let DoSpec::Iterator { values, .. } = spec else {
            return false;
        };
        child == body && *next < values.len()
    }

    /// A checked, hosted small List can use the same real rebinding as an atom.
    pub(in crate::runtime) fn named_list_due(&self, child: &Expr) -> bool {
        let Pending::Body {
            body,
            spec: DoSpec::Iterator { values, .. },
            next,
            ..
        } = &self.pending
        else {
            return false;
        };
        if self.name.name() != "Do"
            || self.block.is_some()
            || self.binding.is_none()
            || *next >= values.len()
        {
            return false;
        }
        let Expr::Call { head, args } = child else {
            return false;
        };
        matches!(head.as_ref(), Expr::Atom(Atom::Symbol(h)) if h.is_system_name("List") && h.identity().is_none())
            && (1..=4).contains(&args.len())
            && args
                .iter()
                .all(|a| matches!(a, Expr::Atom(Atom::Integer(rum_core::IntValue::Small(_)))))
            && child == body
    }

    pub(in crate::runtime) fn rearm_named(&mut self, s: &mut Session, child: &Expr) -> bool {
        self.named_trip_due(child) && self.rearm_known_named(s)
    }

    fn stored_symbol_body(&self, symbol: Symbol) -> bool {
        matches!(
            &self.pending,
            Pending::Body { body: Expr::Atom(Atom::Symbol(name)), .. } if *name == symbol
        )
    }

    /// True when the iteration body is the bare symbol `symbol` and the host
    /// may deliver its immediate atom own value from the scope turn instead
    /// of compiling bytecode. Only `Do` bodies qualify; named iterators need
    /// a binding for another symbol so the read cannot change with the trip.
    pub(in crate::runtime) fn hosts_symbol_body(&self, symbol: Symbol) -> bool {
        if self.name.name() != "Do" || self.block.is_some() || !self.stored_symbol_body(symbol) {
            return false;
        }
        let Pending::Body { spec, .. } = &self.pending else {
            return false;
        };
        match spec {
            DoSpec::Count(_) => self.binding.is_none(),
            DoSpec::Iterator {
                symbol: iterator, ..
            } => self.binding.is_some() && *iterator != symbol,
        }
    }

    pub(in crate::runtime) fn counted_symbol_trip_due(&self, symbol: Symbol) -> bool {
        if self.binding.is_some() || self.block.is_some() || self.name.name() != "Do" {
            return false;
        }
        let Pending::Body { spec, next, .. } = &self.pending else {
            return false;
        };
        matches!(spec, DoSpec::Count(_))
            && *next < spec.iteration_count()
            && self.stored_symbol_body(symbol)
    }

    pub(in crate::runtime) fn named_symbol_trip_due(&self, symbol: Symbol) -> bool {
        if self.name.name() != "Do" || self.block.is_some() || self.binding.is_none() {
            return false;
        }
        let Pending::Body {
            spec:
                DoSpec::Iterator {
                    symbol: iterator,
                    values,
                },
            next,
            ..
        } = &self.pending
        else {
            return false;
        };
        *iterator != symbol && *next < values.len() && self.stored_symbol_body(symbol)
    }

    pub(in crate::runtime) fn rearm_symbol_named(
        &mut self,
        s: &mut Session,
        symbol: Symbol,
    ) -> bool {
        if !self.named_symbol_trip_due(symbol) {
            return false;
        }
        let (iterator, value) = {
            let Pending::Body {
                spec:
                    DoSpec::Iterator {
                        symbol: iterator,
                        values,
                    },
                next,
                ..
            } = &self.pending
            else {
                return false;
            };
            let Some(value) = values.get(*next).cloned() else {
                return false;
            };
            (*iterator, value)
        };
        if let Some(binding) = self.binding.as_mut() {
            if binding.rebind_clean(s, iterator, value) {
                if let Pending::Body { next, .. } = &mut self.pending {
                    *next += 1;
                }
                return true;
            }
        }
        self.rearm_known_named(s)
    }

    /// A clean dynamic binding is updated in place; otherwise leave the
    /// delivered trip's binding and enter the next one. A failed check must
    /// not mutate the session or consume an iterator value.
    pub(in crate::runtime) fn rearm_known_named(&mut self, s: &mut Session) -> bool {
        let (symbol, next, depth) = {
            let Pending::Body { next, spec, .. } = &self.pending else {
                return false;
            };
            let DoSpec::Iterator { symbol, values } = spec else {
                return false;
            };
            if values.get(*next).is_none() {
                return false;
            }
            let symbol = *symbol;
            let depth = match &self.binding {
                Some(Binding::Dynamic(bound, depth)) if *bound == symbol => Some(*depth),
                _ => None,
            };
            (symbol, *next, depth)
        };
        let clean_depth = depth.filter(|_| s.dynamic_scope_symbol_state_is_clean(&symbol));
        let pending_value = |pending: &Pending, index: usize| match pending {
            Pending::Body {
                spec: DoSpec::Iterator { values, .. },
                ..
            } => values.get(index).cloned(),
            _ => None,
        };
        if let Some(depth) = clean_depth {
            if let Some(value) = pending_value(&self.pending, next) {
                if s.replace_dynamic_own_value_binding(symbol, depth, value) {
                    if let Pending::Body { next: slot, .. } = &mut self.pending {
                        *slot = next + 1;
                    }
                    return true;
                }
            }
        }
        let Some(value) = pending_value(&self.pending, next) else {
            return false;
        };
        let Some(binding) = self.binding.take() else {
            return false;
        };
        binding.leave(s);
        self.binding = Some(Binding::enter(s, symbol, value));
        if let Pending::Body { next: slot, .. } = &mut self.pending {
            *slot = next + 1;
        }
        true
    }

    fn advance(
        &mut self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Action, EvalError> {
        let name = self.name.name();
        match &mut self.pending {
            Pending::Bounds(args) => {
                let evaluated = result?;
                let consumer = match name {
                    "Table" => IterationConsumer::Table,
                    "Sum" => IterationConsumer::Sum,
                    "Product" => IterationConsumer::Product,
                    "Do" => IterationConsumer::Do,
                    _ => return Err(EvalError::VmError(format!("invalid iterator {name}"))),
                };
                if name == "Table" && args.len() == 2 {
                    if let Some(value) = table_fast_path::eval_single_spec_constant_table_fast_path(
                        s, &args[0], &evaluated,
                    )? {
                        return Ok(Action::Break(value));
                    }
                }
                let Some(spec) = parse_do_spec(s, &evaluated, consumer)? else {
                    return Ok(Action::Break(s.invalid_call_with_arg_form(
                        name,
                        args,
                        "expected a supported repetition count or iterator specification",
                    )));
                };
                let spec = if name == "Table" && args.len() == 2 {
                    match table_fast_path::eval_single_spec_table_fast_path(s, &args[0], spec) {
                        Ok(value) => return Ok(Action::Break(value)),
                        Err(spec) => spec,
                    }
                } else {
                    spec
                };
                let body = build_iteration_body_or_nested(args, 0, name);
                let collected = if name == "Do" {
                    Vec::new()
                } else {
                    Vec::with_capacity(spec.iteration_count())
                };
                self.pending = Pending::Body {
                    body,
                    spec,
                    next: 0,
                    collected,
                };
            }
            Pending::Body { collected, .. } => match (name, result) {
                ("Do", Ok(_) | Err(EvalError::Continue)) => (),
                ("Do", Err(EvalError::Break)) => return Ok(Action::Break(system_expr("Null"))),
                (_, result) => collected.push(result?),
            },
            Pending::Aggregate => return result.map(Action::Break),
        }
        let Pending::Body {
            body,
            spec,
            next,
            collected,
        } = &mut self.pending
        else {
            return Err(EvalError::VmError("expected iterator body".into()));
        };
        if *next < spec.iteration_count() {
            if let DoSpec::Iterator { symbol, values } = spec {
                self.binding = Some(Binding::enter(s, *symbol, values[*next].clone()));
            }
            *next += 1;
            return Ok(Action::Continue(body.clone()));
        }
        let items = std::mem::take(collected);
        self.pending = Pending::Aggregate;
        Ok(match name {
            "Do" => Action::Break(system_expr("Null")),
            "Table" => Action::Break(Expr::call(system_expr("List"), items)),
            _ => Action::Continue(Expr::call(
                system_expr(if name == "Sum" { "Plus" } else { "Times" }),
                items,
            )),
        })
    }
}
