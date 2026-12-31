//! The comparison matrix is scalar storage. It has no expression roots of
//! its own. The native handler borrows from its caller and the option reader;
//! only the cursor, a real wait and the outgoing call need owned expressions.
use super::*;
use crate::runtime::debug_tools::resources::{MemoryOwner, retained_expr_bytes};
use crate::runtime::kernel_api::SuspensionFrame;
use rum_core::Atom;

// A top-level owned String is cloned at its length. A call shares both
// containers, so all nested capacities survive the clone.
// Keep the recursive memory reader inside the runtime. Specializing it
// through the downstream iterator would affect every armed VM checkpoint.
#[inline(never)]
fn copied(bytes: Option<usize>, values: &mut dyn Iterator<Item = &Expr>) -> Option<usize> {
    let mut total = bytes?;
    for e in values {
        let cost = match e {
            Expr::Atom(Atom::String(text)) => size_of::<Expr>().checked_add(text.len())?,
            _ => retained_expr_bytes(e),
        };
        total = total.checked_add(cost)?;
    }
    Some(total)
}

struct ScopedStorage<'a> {
    session: &'a mut Session,
    outer: usize,
}

impl Drop for ScopedStorage<'_> {
    fn drop(&mut self) {
        self.session.engine.debug.same_test_bytes = self.outer;
        self.session.refresh_memory_owner(MemoryOwner::VmExecution);
    }
}

impl Session {
    // Like enforce_vm_storage, this must not satisfy any builtin's Preflight
    // obligation. Only the existing owners and this one allocation overlap.
    fn check_same_test_bytes(&mut self, bytes: Option<usize>) -> Result<(), EvalError> {
        if let Some(limit) = self.current_memory_limit {
            let total = self
                .checkpoint_memory_proxy_bytes()
                .and_then(|s| s.checked_add(self.retained_admission_bytes()?))
                .and_then(|n| n.checked_add(bytes?));
            if total.is_none_or(|n| n > limit) {
                #[cfg(feature = "test-continuation-slots")]
                self.test_note_relation("refusal", bytes.unwrap_or(usize::MAX), limit);
                return Err(EvalError::MemoryConstraintExceeded { limit });
            }
            #[cfg(feature = "test-continuation-slots")]
            self.test_note_relation("grant", bytes.unwrap_or_default(), limit);
        } else if bytes.is_none() {
            return Err(EvalError::MemoryConstraintExceeded { limit: usize::MAX });
        }
        Ok(())
    }

    /// Check the imminent VM cursor or pair call. No credit is issued or
    /// retained. The VM will charge the actual payload on taking ownership.
    #[doc(hidden)]
    pub fn admit_same_test_storage<'a>(
        &mut self,
        storage: Option<usize>,
        clones: impl IntoIterator<Item = &'a Expr>,
    ) -> Result<(), EvalError> {
        if self.current_memory_limit.is_none() && storage.is_some() {
            return Ok(());
        }
        self.check_same_test_bytes(copied(storage, &mut clones.into_iter()))
    }

    /// Publish fixed native working storage across nested evaluations.
    /// This subtotal is separate from active_bytes, which the borrowed VM
    /// overwrites at instruction boundaries. Even unarmed calls may run
    /// MemoryInUse or install a local memory limit.
    #[doc(hidden)]
    pub fn with_same_test_storage<T>(
        &mut self,
        bytes: Option<usize>,
        run: impl FnOnce(&mut Session) -> Result<T, EvalError>,
    ) -> Result<T, EvalError> {
        // A waking receiver can just have handed its rows back to the driver.
        if self.resuming_suspension.is_some() {
            self.refresh_memory_owner(MemoryOwner::ResumingSuspension);
        }
        self.check_same_test_bytes(bytes)?;
        let outer = self.engine.debug.same_test_bytes;
        self.engine.debug.same_test_bytes = bytes.and_then(|b| outer.checked_add(b)).ok_or(
            EvalError::MemoryConstraintExceeded {
                limit: self.current_memory_limit.unwrap_or(usize::MAX),
            },
        )?;
        let guard = ScopedStorage {
            session: self,
            outer,
        };
        guard.session.refresh_memory_owner(MemoryOwner::VmExecution);
        run(guard.session)
    }

    /// After the native scope has ended, admit the actual receiver payload
    /// and the queue growth before installation. Retire the child on refusal
    /// so its open return slot cannot mask the original error.
    #[doc(hidden)]
    pub fn admit_same_test_wait<F: SuspensionFrame>(&mut self, frame: F) -> Result<F, EvalError> {
        if self.current_memory_limit.is_some() {
            // A native child can first queue a VM receiver and its guards.
            // Reserve that position before asking for this frame's growth.
            self.reserve_vm_child();
            let bytes = self
                .pending_frame_allocation_bytes::<F>()
                .and_then(|shell| shell.checked_add(vm_payload_bytes(|v| frame.trace_roots(v))));
            if let Err(error) = self.check_same_test_bytes(bytes) {
                // A discard can itself run guest cleanup.
                drop(frame);
                if self.pending_suspension.as_ref().is_some() {
                    self.discard_nested_input();
                }
                return Err(error);
            }
        }
        Ok(frame)
    }
}
