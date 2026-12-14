//! VM execution segments are thread-local. An input wait publishes one
//! legacy sample. Instruction steps and native handoffs only detach clocks.
use super::*;

impl Live {
    /// A definition handler must not publish into a replacement epoch.
    pub(super) fn finish(self, outcome: Outcome) -> bool {
        let key = self.extent.key;
        match self.token {
            Token::Open(mut invocation) => {
                let Some(call) = invocation.take() else {
                    return false;
                };
                let valid = call.vm_epoch().is_valid();
                if let Some(clock) = self.clock.filter(|_| valid) {
                    clock.finish(key, Some(outcome));
                }
                call.finish(outcome);
                valid
            }
            Token::Resumed(boundary, segment) => {
                let valid = boundary.epoch.is_valid();
                if let Some(clock) = self.clock.filter(|_| valid) {
                    clock.finish(key, Some(outcome));
                }
                drop(segment);
                boundary.complete(outcome);
                valid
            }
        }
    }

    pub(super) fn save(self, input: bool) -> Option<Saved> {
        let sample = !input && self.clock.is_some();
        let extent = self.extent;
        let record = match self.token {
            Token::Open(mut invocation) => {
                let call = invocation.take()?;
                if let Some(clock) = self.clock.filter(|_| input && call.vm_epoch().is_valid()) {
                    clock.finish(extent.key, None);
                }
                call.vm_park(input, extent.explicit)?
            }
            Token::Resumed(boundary, segment) => {
                if input && boundary.epoch.is_valid() {
                    if let Some(clock) = self.clock {
                        clock.finish(extent.key, None);
                    }
                    if !extent.explicit {
                        boundary.vm_retain();
                    } else if let Some(segment) = &segment {
                        segment.pause();
                    }
                }
                drop(segment);
                boundary
            }
        };
        Some(Saved {
            extent,
            record,
            sample,
        })
    }
}

impl Active {
    #[inline]
    pub(in crate::runtime::vm) fn resume(parked: Option<Box<Parked>>) -> Self {
        parked.map_or_else(Self::default, Self::restore)
    }

    #[cold]
    fn restore(parked: Box<Parked>) -> Self {
        let mut active = Self::default();
        for Saved {
            extent,
            record,
            sample,
        } in parked.0
        {
            if record.epoch.is_valid() && active.reserve(&record.epoch) {
                let guard = extent
                    .source
                    .filter(|s| Some(*s) != evaluation_profile_current_source_symbol())
                    .map(evaluation_profile_definition_source);
                let segment = record.vm_resume_segment();
                let clock = sample.then(|| Physical::start(extent.key));
                active.0.push(Live {
                    extent,
                    token: Token::Resumed(record, segment),
                    clock,
                    _source: guard,
                });
            }
        }
        active
    }

    /// Charge the active diagnostic buffer to the current epoch before
    /// opening a TLS frame. A reset can replace the owner mid-evaluation.
    fn reserve(&mut self, epoch: &Arc<Epoch>) -> bool {
        let capacity = self.0.capacity();
        let wanted = if capacity == self.0.len() {
            capacity.saturating_mul(2).max(4)
        } else {
            capacity
        };
        let bytes = wanted.saturating_mul(size_of::<Live>());
        match &mut self.1 {
            Some((owner, storage)) if Arc::ptr_eq(owner, epoch) => {
                if wanted == capacity {
                    return true;
                }
                if !storage.resize(bytes) {
                    epoch.retire(Retire::DiagnosticCap);
                    return false;
                }
            }
            _ => {
                let Some(storage) = epoch.storage(bytes) else {
                    return false;
                };
                self.1 = Some((Arc::clone(epoch), storage));
            }
        }
        self.0.reserve_exact(wanted - self.0.len());
        let actual = self.0.capacity();
        if actual != wanted {
            if let Some((_, storage)) = &mut self.1 {
                if !storage.resize(actual.saturating_mul(size_of::<Live>())) {
                    epoch.retire(Retire::DiagnosticCap);
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn start(
        &mut self,
        s: &Session,
        extent: Extent,
        policy: Policy,
        guard: Option<EvaluationProfileSourceGuard>,
    ) {
        if let Some(call) = Call::start(s, extent.key, policy) {
            if !self.reserve(call.vm_epoch()) {
                return;
            }
            let clock = Physical::start(extent.key);
            let invocation = Invocation::open(call, extent.key);
            self.0.push(Live {
                extent,
                token: Token::Open(invocation),
                clock: Some(clock),
                _source: guard,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::profiling::logical::{epoch, test_support};

    #[test]
    fn active_capacity_moves_to_the_new_epoch_and_refunds_on_unwind() {
        let enabled = test_support::enabled();
        let first = test_support::epoch();
        let before = first.test_budget_bytes();
        let mut active = Active::default();
        assert!(active.reserve(&first));
        let bytes = active.0.capacity() * size_of::<Live>();
        assert!(bytes > 0);
        assert_eq!(
            first.test_budget_bytes(),
            before + bytes,
            "live profile capacity"
        );
        epoch::reset_for_lease(enabled.lease());
        let held = first.test_budget_bytes();
        let second = test_support::epoch();
        let initial = second.test_budget_bytes();
        assert!(active.reserve(&second));
        assert_eq!(first.test_budget_bytes() + bytes, held);
        assert_eq!(second.test_budget_bytes(), initial + bytes);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _owned = active;
            panic!("live profile unwind");
        }));
        assert_eq!(
            result.unwrap_err().downcast_ref::<&str>(),
            Some(&"live profile unwind")
        );
        assert_eq!(second.test_budget_bytes(), initial);
    }
}
