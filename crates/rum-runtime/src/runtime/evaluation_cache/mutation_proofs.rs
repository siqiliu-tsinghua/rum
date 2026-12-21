use super::*;
use std::mem::size_of;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime) struct CallStabilityProof {
    pub(in crate::runtime) bloom: StabilityBloom,
    args_key: usize,
    // Keep the head and out-of-line argument payload across an in-place edit.
    // Recompute the argument slots from the final Vec capacity.
    non_slot_bytes: usize,
}

impl CallStabilityProof {
    fn from_entry(entry: &CallStabilityCacheEntry) -> Self {
        Self {
            bloom: entry.bloom,
            args_key: entry.args.ptr_key(),
            non_slot_bytes: entry.payload_bytes as usize
                - entry.args.capacity() * size_of::<Expr>(),
        }
    }

    #[inline]
    pub(in crate::runtime) fn update_arg(
        &mut self,
        cache: &CallStabilityCache,
        previous: Option<&Expr>,
        updated: &Expr,
    ) {
        if let Some(old) = previous {
            self.non_slot_bytes -= cache.extra_bytes(old);
        }
        self.non_slot_bytes = self
            .non_slot_bytes
            .saturating_add(cache.extra_bytes(updated));
    }
}

impl Session {
    pub(in crate::runtime) fn has_valid_call_stability_proof_for_key(
        &self,
        key: CallStabilityCacheKey,
    ) -> bool {
        let Some(entry) = self.call_stability_cache.get(&key) else {
            return false;
        };
        CallStabilityCacheKey::new(&entry.head, &entry.args) == key
            && self.call_stability_entry_outcome(entry, &entry.head, &entry.args)
                == CallStabilityProfileOutcome::Hit
            && entry.stable
    }

    pub(in crate::runtime) fn take_call_stability_proof(
        &mut self,
        head: &SharedExpr,
        args: &SharedArgs,
    ) -> Option<CallStabilityProof> {
        self.take_call_stability_proof_for_key(CallStabilityCacheKey::new(head, args))
    }

    pub(in crate::runtime) fn take_call_stability_proof_for_key(
        &mut self,
        key: CallStabilityCacheKey,
    ) -> Option<CallStabilityProof> {
        let entry = self.call_stability_cache.remove(key)?;
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::CallStabilityCache,
        );
        if entry.stable
            && self.call_stability_entry_outcome(&entry, &entry.head, &entry.args)
                == CallStabilityProfileOutcome::Hit
        {
            Some(CallStabilityProof::from_entry(&entry))
        } else {
            None
        }
    }

    pub(in crate::runtime) fn reinsert_call_stability_proof(
        &mut self,
        head: SharedExpr,
        args: SharedArgs,
        proof: CallStabilityProof,
    ) {
        let bytes = if proof.args_key == args.ptr_key() {
            proof
                .non_slot_bytes
                .saturating_add(args.capacity() * size_of::<Expr>())
        } else {
            // Copy-on-write clones inline strings, which may shed spare capacity.
            self.call_stability_cache.payload_bytes(&head, &args)
        };
        self.insert_call_stability_result(head, args, proof.bloom, bytes);
    }

    pub(in crate::runtime) fn evict_call_stability_path(
        &mut self,
        path: &[(&SharedExpr, &SharedArgs)],
    ) {
        for &(head, args) in path {
            self.evict_call_stability_keys(&[CallStabilityCacheKey::new(head, args)]);
        }
    }

    pub(in crate::runtime) fn evict_call_stability_keys(&mut self, keys: &[CallStabilityCacheKey]) {
        for key in keys {
            if self.call_stability_cache.remove(*key).is_some() {
                self.refresh_memory_owner(
                    crate::runtime::debug_tools::resources::MemoryOwner::CallStabilityCache,
                );
            }
        }
    }
}
