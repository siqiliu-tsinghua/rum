//! The first active application lives inline. Only nested applications need a
//! hash index. A unary call can be compared without allocating a call tree.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, expr_as_symbol, should_track_evaluation_cycle};
use rum_core::{Atom, Expr, Symbol};
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Hash, rum_derive::FrameRootTrace)]
enum Key {
    Unary(Symbol, Expr),
    Expr(Expr),
}

impl Key {
    fn error(self) -> EvalError {
        let value = match self {
            Self::Expr(expr) => expr,
            Self::Unary(name, arg) => Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg]),
        };
        EvalError::EvaluationCycleDetected {
            expr: value.to_string(),
        }
    }
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(super) struct Active {
    first: Option<(usize, u64, Key)>,
    nested: Option<Box<Nested>>,
}

#[derive(Default, rum_derive::FrameRootTrace)]
struct Nested {
    entries: Vec<(usize, (u64, Key))>,
    index: HashSet<(u64, Key)>,
}

impl Active {
    pub(super) fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    pub(super) fn enter_unary(
        &mut self,
        depth: usize,
        epoch: u64,
        name: Symbol,
        arg: &Expr,
    ) -> Result<(), EvalError> {
        if matches!(arg, Expr::Atom(_)) {
            return self.insert(depth, epoch, Key::Unary(name, arg.clone()));
        }
        self.enter(
            depth,
            epoch,
            Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg.clone()]),
        )
    }

    pub(super) fn enter(&mut self, depth: usize, epoch: u64, value: Expr) -> Result<(), EvalError> {
        if !should_track_evaluation_cycle(&value) {
            return Ok(());
        }
        if let Expr::Call { head, args } = &value {
            if let (Some(name), [arg]) = (expr_as_symbol(head), args.as_ref()) {
                return self.insert(depth, epoch, Key::Unary(*name, arg.clone()));
            }
        }
        self.insert(depth, epoch, Key::Expr(value))
    }

    fn insert(&mut self, depth: usize, epoch: u64, key: Key) -> Result<(), EvalError> {
        let Some((_, first_epoch, first)) = &self.first else {
            self.first = Some((depth, epoch, key));
            return Ok(());
        };
        if *first_epoch == epoch && first == &key {
            return Err(key.error());
        }
        let nested = self.nested.get_or_insert_with(Box::default);
        let pair = (epoch, key);
        if !nested.index.insert(pair.clone()) {
            return Err(pair.1.error());
        }
        nested.entries.push((depth, pair));
        Ok(())
    }

    pub(super) fn leave(&mut self, depth: usize) {
        if let Some(nested) = self.nested.as_mut() {
            while nested
                .entries
                .last()
                .is_some_and(|(entry, _)| *entry > depth)
            {
                if let Some((_, key)) = nested.entries.pop() {
                    nested.index.remove(&key);
                }
            }
        }
        if self
            .first
            .as_ref()
            .is_some_and(|(entry, _, _)| *entry > depth)
        {
            self.first = None;
        }
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        if let Some(nested) = &self.nested {
            v.visit_vm_capacity(1, size_of::<Nested>());
            v.visit_vm_capacity(nested.entries.capacity(), size_of::<(usize, (u64, Key))>());
            v.visit_vm_capacity(nested.index.capacity(), size_of::<(u64, Key)>());
        }
    }
}
