//! Request-local owner for the walk's scratch capacity and rebuilt slots.
//! Existing shared allocations belong to the input and are never expanded
//! into a recursive expression-size estimate.
use super::super::*;
use crate::runtime::debug_tools::resources::retained_atom_extra_bytes;

pub(in crate::runtime) struct Budget<'a> {
    session: &'a Session,
    bytes: usize,
    elements: usize,
}

type KeySet<K> = std::collections::HashSet<K, std::hash::BuildHasherDefault<ExprCacheHasher>>;

const ARC_HEADER: usize = 2 * size_of::<usize>();

impl<'a> Budget<'a> {
    pub(in crate::runtime) fn new(session: &'a Session) -> Self {
        Self {
            session,
            bytes: 0,
            elements: 0,
        }
    }

    pub(in crate::runtime) fn poll(&self) -> Result<(), EvalError> {
        self.session.poll_vm_wake()
    }

    fn exhausted(&self) -> EvalError {
        EvalError::MemoryConstraintExceeded {
            limit: self.session.current_memory_limit.unwrap_or(usize::MAX),
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), EvalError> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| self.exhausted())?;
        self.session
            .enforce_active_memory_limit_for_projected_bytes(self.bytes)
    }

    fn slots(&mut self, count: usize) -> Result<(), EvalError> {
        self.elements = self
            .elements
            .checked_add(count)
            .ok_or_else(|| self.exhausted())?;
        self.session
            .enforce_generated_element_limit_for_count(self.elements)
    }

    #[inline]
    pub(in crate::runtime) fn reserve<T>(
        &mut self,
        v: &mut Vec<T>,
        more: usize,
    ) -> Result<(), EvalError> {
        self.charge(more.saturating_mul(size_of::<T>()))?;
        v.try_reserve_exact(more).map_err(|_| self.exhausted())?;
        let extra = v.capacity().saturating_sub(v.len() + more);
        if extra > 0 {
            self.charge(extra.saturating_mul(size_of::<T>()))?;
        }
        Ok(())
    }

    pub(in crate::runtime) fn push<T>(&mut self, v: &mut Vec<T>, item: T) -> Result<(), EvalError> {
        if v.len() == v.capacity() {
            self.reserve(v, v.len().max(4))?;
        }
        v.push(item);
        Ok(())
    }

    pub(in crate::runtime) fn key_set<K: Eq + std::hash::Hash>(
        &mut self,
        count: usize,
    ) -> Result<KeySet<K>, EvalError> {
        let mut keys = std::collections::HashSet::default();
        self.charge(count.saturating_mul(size_of::<K>()))?;
        keys.try_reserve(count).map_err(|_| self.exhausted())?;
        self.charge((keys.capacity() - count).saturating_mul(size_of::<K>()))?;
        Ok(keys)
    }

    pub(in crate::runtime) fn entry<K: Eq + std::hash::Hash>(
        &mut self,
        map: &mut HashMap<K, usize>,
    ) -> Result<(), EvalError> {
        let old = map.capacity();
        if map.len() == old {
            // Project the next doubling before reserve. Check the reported
            // capacity as well, independent of the table's growth policy.
            let target = old.saturating_add(1).saturating_mul(2).max(4);
            let slot = size_of::<(K, usize)>();
            self.charge((target - old).saturating_mul(slot))?;
            map.try_reserve(1).map_err(|_| self.exhausted())?;
            if map.capacity() > target {
                self.charge((map.capacity() - target).saturating_mul(slot))?;
            }
        }
        Ok(())
    }

    pub(in crate::runtime) fn head(&mut self) -> Result<(), EvalError> {
        self.slots(1)?;
        self.charge(ARC_HEADER + size_of::<Expr>())
    }

    #[inline]
    pub(in crate::runtime) fn arguments(&mut self, count: usize) -> Result<Vec<Expr>, EvalError> {
        self.slots(count)?;
        self.charge(ARC_HEADER + size_of::<Vec<Expr>>())?;
        let mut v = Vec::new();
        self.reserve(&mut v, count)?;
        Ok(v)
    }

    pub(in crate::runtime) fn atom(&mut self, atom: &Atom) -> Result<(), EvalError> {
        let bytes = retained_atom_extra_bytes(atom);
        if bytes > 0 {
            self.charge(bytes)?;
        }
        Ok(())
    }

    pub(in crate::runtime) fn copy(&mut self, value: &Expr) -> Result<Expr, EvalError> {
        if let Expr::Atom(atom) = value {
            self.atom(atom)?;
        }
        Ok(value.clone())
    }
}
