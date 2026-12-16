//! The first active application lives inline. Only nested applications need a
//! hash index. A unary call can be compared without allocating a call tree.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, expr_as_symbol, should_track_evaluation_cycle};
use rum_core::{Atom, Expr, Symbol};
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};

const NESTED_INDEX_THRESHOLD: usize = 8;

#[derive(Default)]
struct CycleHasher(u64);

impl CycleHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for CycleHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while let [a, b, c, d, e, f, g, h, rest @ ..] = bytes {
            self.add(u64::from_ne_bytes([*a, *b, *c, *d, *e, *f, *g, *h]));
            bytes = rest;
        }
        while let [a, b, c, d, rest @ ..] = bytes {
            self.add(u64::from(u32::from_ne_bytes([*a, *b, *c, *d])));
            bytes = rest;
        }
        while let [a, b, rest @ ..] = bytes {
            self.add(u64::from(u16::from_ne_bytes([*a, *b])));
            bytes = rest;
        }
        if let [byte, ..] = bytes {
            self.add(u64::from(*byte));
        }
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.add(u64::from(value));
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.add(u64::from(value));
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.add(u64::from(value));
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }
}

type CycleIndex = HashSet<(u64, Key), BuildHasherDefault<CycleHasher>>;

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
    index: Option<CycleIndex>,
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
        if let Some(index) = &mut nested.index {
            if !index.insert(pair.clone()) {
                return Err(pair.1.error());
            }
        } else {
            if nested.entries.iter().any(|(_, existing)| existing == &pair) {
                return Err(pair.1.error());
            }
            if nested.entries.len() + 1 >= NESTED_INDEX_THRESHOLD {
                let mut index = CycleIndex::default();
                index.reserve(nested.entries.len() + 1);
                for (_, existing) in &nested.entries {
                    index.insert(existing.clone());
                }
                index.insert(pair.clone());
                nested.index = Some(index);
            }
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
                    if let Some(index) = &mut nested.index {
                        index.remove(&key);
                    }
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
            if let Some(index) = &nested.index {
                v.visit_vm_capacity(index.capacity(), size_of::<(u64, Key)>());
            }
        }
    }
}

// Keep the compile-time root proof for both in-progress cycle history and
// the suspended evaluation that owns it, including its parked representation.
#[cfg(test)]
const _: fn() = || {
    fn assert_traces<T: FrameRootTrace>() {}
    assert_traces::<Active>();
    assert_traces::<super::machine::Machine>();
    assert_traces::<super::boundary::Parked>();
};
