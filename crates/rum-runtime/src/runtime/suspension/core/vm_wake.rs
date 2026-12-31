//! Validate the original input kind and convert a host reply only while
//! its machine, dynamic scopes and any native consumers are still owned.
use super::*;

impl Session {
    pub(in crate::runtime) fn resume_vm_boundary(
        &mut self,
        reply: Option<impl Into<String>>,
    ) -> Result<Expr, EvalError> {
        let wait = self
            .pending_suspension
            .as_ref()
            .ok_or_else(|| EvalError::VmError("missing parked VM".into()))?;
        // Retained-cursor entries created during this wake carry the
        // resuming suspension's stable generation; the boundary guard
        // consumes exactly those on every exit.
        let wake_generation = wait.generation;
        let mut machines = 0;
        let mut input_kind = None;
        let mut native = false;
        wait.frames.visit(|entry| match entry {
            EntryRef::Value(ValueSlot::Vm(frame)) => match frame.role() {
                VmRole::Machine(kind) => {
                    if machines == 0 {
                        input_kind = kind;
                    }
                    machines += 1;
                }
                VmRole::Native => native = true,
                VmRole::Scope(_) => (),
            },
            _ => native = true,
        });
        if machines == 0 {
            return Err(EvalError::VmError("expected a parked VM".into()));
        }
        let reply = match (input_kind, reply) {
            (Some(kind), Some(line)) => Some((kind, line)),
            (None, None) => None,
            _ => return Err(EvalError::VmError("wrong VM reply kind".into())),
        };
        // An armed wake must keep the actual queue charged while the
        // host reply is checked. A guest file can reinstall a local limit.
        if machines == 1
            && !native
            && !wait.frames.is_profiled()
            && self.current_memory_limit.is_none()
            && wait.guest_form_environment.is_none()
        {
            return self.resume_lone_vm(reply);
        }
        // The native continuation consumes its reply at the head of the queue.
        // The validated result reaches the machine in its expression slot.
        // A host input wake checks cancel/deadline before conversion; the
        // generic typed resume keeps its own continuation slot validation
        // order, so an error identity survives an expired success check.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.resume_vm_slots(|s| s.checked_vm_reply(reply))
        }));
        match result {
            Ok(value) => {
                // Every wake-origin retained cursor entry of this wake ends
                // here: a completed or failed resumed body still owns one
                // unless a freeze or successor transfer inside the boundary
                // consumed it first. The removal is bookkeeping only; the
                // test-build observer asserts the postconditions.
                self.consume_wake_origin_cursor_entries(wake_generation);
                value
            }
            Err(payload) => {
                self.consume_wake_origin_cursor_entries(wake_generation);
                if let Some(owner) = self.resuming_suspension.take() {
                    self.refresh_memory_owner(
                        crate::runtime::debug_tools::resources::MemoryOwner::ResumingSuspension,
                    );
                    self.unwind_vm_worklist(Some(owner));
                }
                std::panic::resume_unwind(payload)
            }
        }
    }

    /// While the VM is still in the native ABI, the leaf owns the input
    /// queue. A newly appended consumer cannot run ahead of its VM child.
    pub(in crate::runtime) fn vm_input_slot(&self) -> Option<(SuspensionGeneration, usize)> {
        let owner = self.pending_suspension.as_ref()?;
        let mut entries = 0;
        owner.frames.visit(|_| entries += 1);
        Some((owner.generation, entries))
    }

    #[cfg(test)]
    pub(in crate::runtime) fn pending_vm_cleanups(&self) -> (usize, usize) {
        let mut counts = (0, 0);
        self.pending_suspension
            .as_ref()
            .unwrap()
            .frames
            .visit(|entry| {
                if let EntryRef::Value(ValueSlot::Vm(parked)) = entry {
                    let (primary, armed) = parked.cleanup_counts();
                    counts.0 += primary;
                    counts.1 += armed;
                }
            });
        counts
    }

    #[cfg(test)]
    pub(in crate::runtime) fn pending_vm_return_slots(&self) -> usize {
        let mut count = 0;
        if let Some(owner) = self.pending_suspension.as_ref() {
            owner.frames.visit(|entry| {
                if matches!(entry, EntryRef::Value(ValueSlot::Vm(f)) if matches!(f.role(), VmRole::Machine(_)))
                {
                    count += 1;
                }
            });
        }
        count
    }

    /// Convert host input at the wake slot, after reinstalling the original
    /// guest environment. Keep diagnostic text only if it was really read.
    pub(in crate::runtime) fn resume_vm_with_input(
        &mut self,
        raw: impl Into<String>,
    ) -> (Result<Expr, EvalError>, Option<String>) {
        struct Reply<F>(F);
        impl<F: FnOnce() -> String> From<Reply<F>> for String {
            fn from(reply: Reply<F>) -> Self {
                reply.0()
            }
        }
        let mut text = None;
        let outcome = self.resume_vm_boundary(Some(Reply(|| text.insert(raw.into()).clone())));
        (outcome, text)
    }

    pub(super) fn lone_vm_reply(
        &mut self,
        reply: Option<(RuntimeInputKind, impl Into<String>)>,
        owner: SuspendedEvaluation,
    ) -> (SuspendedEvaluation, Result<Expr, EvalError>) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.checked_vm_reply(reply)
        })) {
            Ok(result) => (owner, result),
            Err(payload) => {
                self.unwind_vm_worklist(Some(owner));
                std::panic::resume_unwind(payload)
            }
        }
    }

    pub(super) fn checked_vm_reply(
        &mut self,
        raw: Option<(RuntimeInputKind, impl Into<String>)>,
    ) -> Result<Expr, EvalError> {
        // Conversion is arbitrary host code. Check the *current* thread
        // even for an armed or mixed queue, before calling into that code.
        self.poll_resumed_native_stack()?;
        self.poll_vm_wake()?;
        self.enforce_vm_storage()?;
        let Some((kind, line)) = raw else {
            return Ok(system_expr("Null"));
        };
        let name = match kind {
            RuntimeInputKind::Input => "Input",
            RuntimeInputKind::InputString => "InputString",
        };
        if let Err(denied) = self.ensure_capability_allowed(name, Capability::Interactive) {
            return Ok(denied);
        }
        let value = Expr::string(line.into());
        // Into<String> is host code; it may itself signal a cancellation.
        self.poll_vm_wake()?;
        // A late reservation adopted this plain wake. Its cancel can land
        // inside that conversion or from another thread while the wake's own
        // poll is unarmed, and the reply is still undelivered: refuse it
        // here so the wait is never published with the host's answer. The
        // resume retires the wait and finishes the reservation in the same
        // call.
        if self.pending_accepted_request_is_cancelled() {
            return Err(EvalError::Cancelled);
        }
        self.enforce_active_resource_limits_for_expr(&value)?;
        Ok(value)
    }

    /// The currently running machine already restored its own guards.
    /// Leave only the still-queued native and caller suffix to abandon.
    pub(in crate::runtime) fn disarm_panicked_vm(&mut self) {
        if let Some(owner) = &mut self.resuming_suspension {
            if matches!(owner.front(), Some(Queued {payload: EntryRef::Value(ValueSlot::Vm(f)), ..}) if matches!(f.role(), VmRole::Machine(_)))
            {
                owner.consume_receiver();
            }
        }
    }
}

impl SuspendedEvaluation {
    /// On a normal return or a panic the machine has already retired its
    /// scopes. On a new wait it armed a fresh set in that generation. Drop
    /// exactly the contiguous old guards before touching a caller.
    pub(super) fn consume_receiver(&mut self) -> Option<Queued<Entry>> {
        let receiver = self.take_front()?;
        if matches!(&receiver.payload, Entry::Value(ValueSlot::Vm(f))
            if matches!(f.role(), VmRole::Machine(_)))
        {
            while matches!(self.front(), Some(Queued {payload: EntryRef::Value(ValueSlot::Vm(f)), ..})
                if matches!(f.role(), VmRole::Scope(_)))
            {
                self.take_front();
            }
        }
        Some(receiver)
    }

    pub(super) fn take_lone_vm_frame(&mut self) -> Result<Arc<Parked>, EvalError> {
        let Some(Queued {
            payload: Entry::Value(ValueSlot::Vm(frame)),
            ..
        }) = self.take_front()
        else {
            return Err(EvalError::VmError("expected a VM continuation".into()));
        };
        while let Some(cell) = self.take_front() {
            if !matches!(cell.payload, Entry::Value(ValueSlot::Vm(ref f)) if matches!(f.role(), VmRole::Scope(_)))
            {
                return Err(EvalError::VmError(
                    "unexpected caller on VM continuation".into(),
                ));
            }
        }
        Ok(frame)
    }
}
