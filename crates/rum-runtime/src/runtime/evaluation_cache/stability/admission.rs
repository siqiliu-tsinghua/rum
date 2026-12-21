use super::*;

impl Session {
    #[inline(never)]
    pub(super) fn cache_call_stability_result(
        &mut self,
        head: &SharedExpr,
        args: &SharedArgs,
        known_bytes: Option<u32>,
        bloom: StabilityBloom,
    ) {
        // Only stable verdicts are worth caching: an unstable expression is
        // about to be rewritten by evaluation, so its entry would pin a dead
        // tree and never be asked again, while stable subtrees are re-checked
        // by their parents for as long as they stay alive.
        let rewritten_dirty_overlap = bloom.intersects(self.stability_rewritten_dirty_bloom);
        if !rewritten_dirty_overlap {
            let bytes = match known_bytes {
                Some(bytes) => bytes as usize,
                None => self.call_stability_cache.payload_bytes(head, args),
            };
            if self.insert_call_stability_result(head.clone(), args.clone(), bloom, bytes) {
                trace_call_stability_insertion(head, args);
            }
        } else {
            record_evaluation_cache_counter(
                &CALL_STABILITY_REWRITTEN_DIRTY_SKIP_COUNT,
                "call_stability_rewritten_dirty_skips",
            );
            record_call_stability_source_head_rewritten_dirty_skip(head.as_ref());
        }
    }

    #[inline(always)]
    pub(in crate::runtime::evaluation_cache) fn insert_call_stability_result(
        &mut self,
        head: SharedExpr,
        args: SharedArgs,
        bloom: StabilityBloom,
        bytes: usize,
    ) -> bool {
        if bytes > CallStabilityCache::MAX_BYTES {
            return false;
        }
        if self.call_stability_cache.len() > call_stability_cache_max_entries() {
            self.clear_call_stability_cache_for_size_cap();
        }
        let key = CallStabilityCacheKey::new(&head, &args);
        let cleared = self.call_stability_cache.insert(
            key,
            CallStabilityCacheEntry {
                generation: self.call_stability_generation,
                head,
                args,
                payload_bytes: bytes as u32,
                stable: true,
                bloom,
                dirty_snapshot: self.stability_dirty_bloom,
            },
        );
        if cleared {
            record_call_stability_size_cap_clear();
        }
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::CallStabilityCache,
        );
        if cleared && self.call_stability_cache.is_empty() {
            return false;
        }
        if Session::snapshot_cache_profile_enabled() {
            record_call_stability_insertion(&self.call_stability_cache, key);
        }
        true
    }

    pub(in crate::runtime::evaluation_cache) fn clear_call_stability_cache_for_size_cap(&mut self) {
        record_call_stability_size_cap_clear();
        self.call_stability_cache.clear();
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::CallStabilityCache,
        );
    }
}

#[inline]
fn trace_call_stability_insertion(_head: &SharedExpr, _args: &SharedArgs) {
    #[cfg(test)]
    record_call_stability_cache_trace(CallStabilityCacheTraceEvent::Insert(Expr::call_shared(
        _head.clone(),
        _args.clone(),
    )));
}

#[cold]
fn record_call_stability_size_cap_clear() {
    record_evaluation_cache_counter(
        &CALL_STABILITY_SIZE_CAP_CLEAR_COUNT,
        "call_stability_size_cap_clears",
    );
    #[cfg(test)]
    record_call_stability_cache_trace(CallStabilityCacheTraceEvent::ClearForSizeCap);
}

#[cold]
fn record_call_stability_insertion(cache: &CallStabilityCache, key: CallStabilityCacheKey) {
    record_evaluation_cache_counter(&CALL_STABILITY_INSERT_COUNT, "call_stability_insertions");
    if let Some(entry) = cache.get(&key) {
        record_call_stability_source_head_insertion(&entry.head);
    }
}
