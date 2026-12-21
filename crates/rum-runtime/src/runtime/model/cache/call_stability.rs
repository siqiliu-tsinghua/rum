use super::*;
use crate::runtime::debug_tools::resources::retained_atom_extra_bytes;
use rum_core::IntValue;
use std::hash::Hash;
use std::mem::size_of;

const SLOT_BYTES: usize = size_of::<(CallStabilityCacheKey, CallStabilityCacheEntry)>();
const EXPR_BYTES: usize = size_of::<Expr>();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) struct CallStabilityCacheKey {
    head: usize,
    args: usize,
}

impl Hash for CallStabilityCacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let head = self.head as u64;
        let args = self.args as u64;
        state.write_u64(head.rotate_left(17) ^ args.wrapping_mul(0x9e3779b97f4a7c15));
    }
}

impl CallStabilityCacheKey {
    pub(in crate::runtime) fn new(head: &SharedExpr, args: &SharedArgs) -> Self {
        Self {
            head: head.ptr_key(),
            args: args.ptr_key(),
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::runtime) struct CallStabilityCacheEntry {
    pub(in crate::runtime) generation: u64,
    pub(in crate::runtime) head: SharedExpr,
    pub(in crate::runtime) args: SharedArgs,
    // Fits in the slot's padding. Admission bounds this by 16 MiB.
    pub(in crate::runtime) payload_bytes: u32,
    pub(in crate::runtime) stable: bool,
    pub(in crate::runtime) bloom: StabilityBloom,
    pub(in crate::runtime) dirty_snapshot: StabilityBloom,
}

type Entries =
    HashMap<CallStabilityCacheKey, CallStabilityCacheEntry, BuildHasherDefault<RuntimeCacheHasher>>;

#[derive(Default)]
pub(in crate::runtime) struct CallStabilityCache {
    entries: Entries,
    payload_bytes: usize,
}

// Only the read side is exposed. All changes to the set of pinned expressions
// must pass through the methods below, including proof consumption and eviction.
impl std::ops::Deref for CallStabilityCache {
    type Target = Entries;

    fn deref(&self) -> &Entries {
        &self.entries
    }
}

impl CallStabilityCache {
    // Includes spare map slots. At the default count limit this leaves room
    // for a 65,536-key integer Association (the index limit) plus small calls,
    // without allowing thousands of distinct 64 KiB lists to pin a session.
    pub(in crate::runtime) const MAX_BYTES: usize = 16 << 20;

    pub(in crate::runtime) fn memory_proxy_bytes(&self) -> usize {
        self.entries.capacity() * SLOT_BYTES + self.payload_bytes
    }

    pub(in crate::runtime) fn clear(&mut self) {
        self.entries.clear();
        self.payload_bytes = 0;
        // A large count override can grow the table beyond the byte budget.
        // A plain clear preserves capacity, even reclaiming tombstones.
        if self.memory_proxy_bytes() > Self::MAX_BYTES {
            self.entries = Entries::default();
        }
    }

    pub(in crate::runtime) fn remove(
        &mut self,
        key: CallStabilityCacheKey,
    ) -> Option<CallStabilityCacheEntry> {
        // HashMap::entry may reserve on a miss, which would change the
        // owner charge even though nothing was removed.
        let entry = self.entries.get(&key)?;
        if CallStabilityCacheKey::new(&entry.head, &entry.args) != key {
            return None;
        }
        self.payload_bytes -= entry.payload_bytes as usize;
        self.entries.remove(&key)
    }

    /// Returns whether this insertion forced a size-cap clear. Check the real
    /// capacity after insertion, including growth, tombstones and replacement.
    #[inline]
    pub(in crate::runtime) fn insert(
        &mut self,
        key: CallStabilityCacheKey,
        entry: CallStabilityCacheEntry,
    ) -> bool {
        self.payload_bytes += entry.payload_bytes as usize;
        if let Some(old) = self.entries.insert(key, entry) {
            self.payload_bytes -= old.payload_bytes as usize;
        }
        if self.memory_proxy_bytes() > Self::MAX_BYTES {
            self.retain_newest(key);
            return true;
        }
        false
    }

    #[cold]
    fn retain_newest(&mut self, key: CallStabilityCacheKey) {
        let newest = self.entries.remove(&key);
        self.clear();
        if let Some(entry) = newest {
            let bytes = entry.payload_bytes as usize;
            // A slots-only overflow released the table. Reserve before
            // checking the charge so the new capacity is included too.
            self.entries.reserve(1);
            if self.memory_proxy_bytes() + bytes <= Self::MAX_BYTES {
                self.entries.insert(key, entry);
                self.payload_bytes = bytes;
            }
        }
    }

    fn inline_bytes(args: &SharedArgs) -> usize {
        EXPR_BYTES + args.capacity() * EXPR_BYTES
    }

    /// Fold charging into the literal List proof. Even a rejected charge
    /// must still inspect every argument for symbols and calls.
    #[inline(never)]
    pub(in crate::runtime) fn literal_list_payload_bytes(
        name: &Symbol,
        args: &SharedArgs,
    ) -> Option<u32> {
        let mut bytes =
            CallStabilityCache::inline_bytes(args) + name.context().len() + name.name().len();
        for arg in args.iter() {
            match arg {
                Expr::Atom(Atom::Integer(IntValue::Small(_))) => {}
                Expr::Atom(atom @ (Atom::Integer(_) | Atom::Rational(_) | Atom::String(_))) => {
                    bytes = bytes.saturating_add(retained_atom_extra_bytes(atom));
                }
                _ => return None,
            }
        }
        Some(bytes.min(u32::MAX as usize) as u32)
    }

    /// Charge one head and all argument slots, including spare capacity.
    /// Shared subtrees count once per occurrence, as in the memory owner walk.
    /// Over-budget results are only used to decline admission.
    #[inline(always)]
    pub(in crate::runtime) fn payload_bytes(&self, head: &SharedExpr, args: &SharedArgs) -> usize {
        let mut bytes = Self::inline_bytes(args);
        if bytes > Self::MAX_BYTES {
            return bytes;
        }
        bytes = bytes.saturating_add(match head.as_ref() {
            Expr::Atom(Atom::Symbol(name)) => name.context().len() + name.name().len(),
            _ => self.extra_bytes(head),
        });
        for arg in args.iter() {
            if matches!(arg, Expr::Atom(Atom::Integer(IntValue::Small(_)))) {
                continue;
            }
            bytes = bytes.saturating_add(self.extra_bytes(arg));
            if bytes > Self::MAX_BYTES {
                break;
            }
        }
        bytes
    }

    /// Bytes outside an already charged Expr slot. A pinned child is immutable,
    /// so its structural charge remains valid even if its verdict is stale.
    #[inline]
    pub(in crate::runtime) fn extra_bytes(&self, expr: &Expr) -> usize {
        match expr {
            Expr::Atom(atom) => retained_atom_extra_bytes(atom),
            Expr::Call { head, args } => self.child_bytes(head, args),
        }
    }

    #[inline(never)]
    fn child_bytes(&self, head: &SharedExpr, args: &SharedArgs) -> usize {
        if let Some(entry) = self.get(&CallStabilityCacheKey::new(head, args)) {
            return entry.payload_bytes as usize;
        }
        self.uncached_call_bytes(head, args)
    }

    // Held children need never have been visited by stability. Bound both
    // work and pending slots by the budget, without recursing on the Rust stack.
    #[inline(never)]
    fn uncached_call_bytes(&self, head: &SharedExpr, args: &SharedArgs) -> usize {
        let mut bytes = Self::inline_bytes(args);
        let mut pending = Vec::new();
        let mut next = Some((head, args));
        while let Some((head, args)) = next {
            if bytes > Self::MAX_BYTES {
                break;
            }
            for expr in std::iter::once(head.as_ref()).chain(args.iter()) {
                let extra = match expr {
                    Expr::Atom(atom) => retained_atom_extra_bytes(atom),
                    Expr::Call { head, args } => {
                        if let Some(entry) = self.get(&CallStabilityCacheKey::new(head, args)) {
                            entry.payload_bytes as usize
                        } else {
                            pending.push((head, args));
                            Self::inline_bytes(args)
                        }
                    }
                };
                bytes = bytes.saturating_add(extra);
                if bytes > Self::MAX_BYTES {
                    return bytes;
                }
            }
            next = pending.pop();
        }
        bytes
    }
}
