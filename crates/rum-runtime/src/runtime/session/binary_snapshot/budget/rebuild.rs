//! Extra matcher and shallow signature storage missing from the held
//! definition proxy. Keep these charges separate from session accounting.

use super::super::{Atom, BigInt, Expr, Rational};
use super::{Budget, MEMORY, Phase, Result};
use rum_core::IntValue;

impl<const VERSION: u16> Budget<VERSION> {
    // A single unsupported argument discards the entire signature vector.
    // In that case neither it nor any of its argument copies are retained.
    pub(in crate::runtime) fn signatures<T>(
        &self,
        build: impl FnOnce() -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let mark = (self.allocated.get(), self.derived.get());
        let result = build()?;
        if result.is_none() {
            self.allocated.set(mark.0);
            self.derived.set(mark.1);
        }
        Ok(result)
    }

    pub(in crate::runtime) fn index_step(&self) -> Result<()> {
        self.poll(Phase::Index)
    }

    pub(in crate::runtime) fn rebuilt_vec<T>(&self, n: usize) -> Result<Vec<T>> {
        self.derived(n.checked_mul(size_of::<T>()).ok_or(MEMORY)?)?;
        self.vec(n)
    }

    pub(in super::super) fn rebuilt_box<T>(&self, value: T) -> Result<Box<T>> {
        self.slots::<T>(1)?;
        self.derived(size_of::<T>())?;
        Ok(Box::new(value))
    }

    // Calls and symbols share handles. Strings and numbers duplicate
    // their payload, in particular an implicit Optional default's head.
    pub(in crate::runtime) fn copy_expr(&self, expr: &Expr) -> Result<Expr> {
        let bytes = match expr {
            Expr::Atom(Atom::String(text)) => {
                self.derived(text.len())?;
                return Ok(Expr::string(self.text(text)?));
            }
            Expr::Atom(Atom::Integer(IntValue::Big(value))) => size_of::<BigInt>() + limbs(value)?,
            Expr::Atom(Atom::Rational(value)) => {
                size_of::<Rational>() + limbs(value.numerator())? + limbs(value.denominator())?
            }
            _ => return Ok(expr.clone()),
        };
        self.charge(bytes)?;
        self.derived(bytes)?;
        Ok(expr.clone())
    }
}

// Round each magnitude separately. The normal accounting proxy uses
// signed byte counts, which may be smaller than the allocated limbs.
#[inline]
fn limbs(value: &BigInt) -> Result<usize> {
    usize::try_from(value.bits().div_ceil(64))
        .ok()
        .and_then(|n| n.checked_mul(8))
        .ok_or(MEMORY)
}
