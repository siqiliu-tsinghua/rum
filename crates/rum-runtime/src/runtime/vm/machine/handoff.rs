//! A native callback can append a typed or expression continuation *after* its
//! guest child has requested input. Order the queue as child, native work,
//! caller. Only one receiver contains the actual machine at any time.
use super::super::boundary::{Boundary, Receiver, Transfer};
use super::super::resources::ParkedMachine;
use super::super::scope::Phase;
use super::{EvalError, Frame, Machine, Session, error};
use crate::runtime::debug_tools::resources::MemoryOwner;

impl Session {
    /// The first insertion after a borrowed child waits must reserve its
    /// return position. A plain tail forward needs no extra queue cell.
    pub(in crate::runtime) fn reserve_vm_child(&mut self) {
        let Some(mut machine) = self.engine.take_native() else {
            return;
        };
        if let Some((index, Frame::NativeReturn(slot))) = machine
            .frames
            .iter()
            .enumerate()
            .rev()
            .find(|(_, f)| matches!(f, Frame::NativeReturn(n) if n.calling()))
        {
            if slot.transfer.is_none() && slot.child.is_some() && slot.child == self.vm_input_slot()
            {
                let receiver = machine.queue_segment(self, true, index + 1);
                if let Frame::NativeReturn(slot) = &mut machine.frames[index] {
                    slot.transfer = receiver;
                }
                // The caller can check admission before lending ends. Its
                // active machine just handed the loader tags to the queue.
                if self.current_memory_limit.is_some() {
                    machine.refresh_active(self, machine.native_enclosing().unwrap_or_default());
                }
            }
        }
        let debug = &mut self.engine.debug;
        debug.native = Some(machine);
    }
}

impl Machine {
    // Each parked checkpoint has a rollback marker which can outlive its
    // cursor during cleanup. Both trace roots, but only the marker publishes
    // the one copy of the tag text until that marker is consumed.
    fn queue_segment(
        &mut self,
        session: &mut Session,
        input: bool,
        floor: usize,
    ) -> Option<Transfer> {
        let frames = self.frames.get(floor..)?;
        let stop = frames
            .iter()
            .position(|f| matches!(f, Frame::NativeReturn(slot) if slot.transfer.is_some()))
            .map_or(frames.len(), |index| index + 1);
        let current = &frames[..stop];
        let end = floor + stop;
        let caller = session.evaluation_depth;
        let depth = self.projected_depth(end).unwrap_or(caller.get());
        let base = match current.last()? {
            Frame::NativeReturn(slot) => slot.base,
            _ => self.values.len(),
        };
        let receiver = Transfer::default();
        // Queuing a future response can clear the public prompt between
        // waits. This receiver retains its own conversion/permission kind.
        let kind = if input {
            Some(session.pending_input_request()?.kind)
        } else {
            None
        };
        let boundary = Boundary::Machine {
            machine: Receiver(receiver.clone()),
            input: kind,
            floor,
            base,
            caller_depth: depth,
        };
        let insert = |session: &mut Session, depth, payload: Boundary| {
            session.evaluation_depth.restore(depth);
            payload.park(session);
            session.evaluation_depth = caller;
        };
        insert(session, depth, boundary);
        #[cfg(test)]
        if input && end == self.frames.len() {
            if let Some(key) = self.direct_input_listener(session) {
                insert(
                    session,
                    depth,
                    Boundary::Scope(
                        super::super::scope::Retirement::Observed(key),
                        self.projected_prefix(end),
                    ),
                );
            }
        }
        for index in (floor..end).rev() {
            if let Frame::Scope(scope) = &mut self.frames[index] {
                #[cfg(any(test, feature = "test-continuation-slots"))]
                if input {
                    if let super::super::scope::Phase::Monitor(m) = &scope.phase {
                        m.count_parked_option();
                    }
                }
                match &mut scope.phase {
                    Phase::File(cursor) => {
                        cursor.leave_segment(session);
                        cursor.keys_in_guard = true;
                    }
                    Phase::Trial(_, trial) => trial.keys_in_guard = true,
                    _ => (),
                }
                if let Some(guard) = scope.phase.retirement_guard(true) {
                    let depth = self.projected_depth(index).unwrap_or(caller.get());
                    insert(
                        session,
                        depth,
                        Boundary::Scope(guard, self.projected_prefix(index)),
                    );
                }
            }
        }
        Some(receiver)
    }

    pub(super) fn park_segment(
        mut self,
        s: &mut Session,
        input: bool,
        floor: usize,
    ) -> Result<(), EvalError> {
        let mut receiver = self
            .queue_segment(s, input, floor)
            .ok_or_else(|| error("missing VM segment on suspension"))?;
        // Each link initially identifies its queued child. Turn it outwards
        // so the child can hand the machine to the next waiting caller.
        for frame in &mut self.frames[floor..] {
            if let Frame::NativeReturn(slot) = frame {
                if let Some(next) = &mut slot.transfer {
                    std::mem::swap(next, &mut receiver);
                }
            }
        }
        self.transfer(s, receiver, MemoryOwner::PendingSuspension)
    }

    pub(super) fn deliver_parent(mut self, s: &mut Session, floor: usize) -> Result<(), EvalError> {
        let Some(Frame::NativeReturn(slot)) = self.frames.last_mut() else {
            return Err(error("missing VM parent on native handoff"));
        };
        let receiver = slot
            .transfer
            .take()
            .ok_or_else(|| error("missing native handoff"))?;
        if self.values.len() != slot.base || self.frames.len() != floor {
            return Err(error("invalid native handoff base"));
        }
        self.transfer(s, receiver, MemoryOwner::ResumingSuspension)
    }

    fn transfer(
        self,
        s: &mut Session,
        receiver: Transfer,
        owner: MemoryOwner,
    ) -> Result<(), EvalError> {
        let mut cell = receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cell.is_some() {
            return Err(error("occupied native handoff"));
        }
        *cell = Some(ParkedMachine(self));
        drop(cell);
        s.refresh_memory_owner(owner);
        Ok(())
    }
}

impl super::super::Engine {
    /// An unarmed native callback can sample S directly or reenter the
    /// session. Only metered machines have published their payload during
    /// the loan. Inspect the others on observation, never on each VM turn.
    pub(in crate::runtime) fn visit_unmetered_loaders(
        &self,
        mut visit: impl FnMut(&crate::runtime::LoaderSnapshot),
    ) {
        let debug = &self.debug;
        let displaced = std::iter::successors(debug.displaced.as_deref(), |m| {
            m.state.as_ref()?.displaced.as_deref()
        });
        for machine in debug.native.as_deref().into_iter().chain(displaced) {
            if machine.state.as_ref().is_some_and(|s| s.meter.is_some()) {
                continue;
            }
            for frame in &machine.frames {
                if let Frame::Scope(scope) = frame {
                    match &scope.phase {
                        Phase::File(c) if !c.keys_in_guard => visit(c.loader()),
                        Phase::Trial(_, t) if !t.keys_in_guard => t.visit_loader(&mut visit),
                        _ => (),
                    }
                }
            }
        }
    }

    fn displace(&mut self, mut machine: Box<Machine>) {
        let debug = &mut self.debug;
        if debug.displaced.is_some() {
            machine.state.get_or_insert_default().displaced = debug.displaced.take();
        }
        debug.displaced = Some(machine);
    }

    fn restore(&mut self) -> Result<Box<Machine>, EvalError> {
        let debug = &mut self.debug;
        if let Some(mut caller) = debug.displaced.take() {
            debug.displaced = caller.state.as_mut().and_then(|s| s.displaced.take());
            return Ok(caller);
        }
        Err(error("missing displaced VM caller"))
    }

    pub(super) fn displace_native(&mut self) -> bool {
        if let Some(caller) = self.take_native() {
            self.displace(caller);
            true
        } else {
            false
        }
    }

    pub(super) fn restore_native(&mut self) -> Result<(), EvalError> {
        let caller = self.restore()?;
        self.lend_native(caller)
    }

    pub(in crate::runtime) fn trace_vm_callers(&self, visitor: &mut dyn super::FrameRootVisitor) {
        use super::FrameRootTrace;
        let debug = &self.debug;
        debug.native.trace_roots(visitor);
        debug.displaced.trace_roots(visitor);
        for roots in &debug.lent_roots {
            roots.as_ref().trace_roots(visitor);
        }
    }
}

impl Machine {
    /// A sweep may run while there is no queued frame yet, or after it has
    /// been consumed. Publish the actual program, locals and prefix without
    /// exposing them to a reentrant evaluator as a native borrow.
    pub(in crate::runtime::vm) fn with_caller_roots<T>(
        &mut self,
        s: &mut Session,
        run: impl FnOnce(&mut Session) -> T,
    ) -> Result<T, EvalError> {
        s.engine.displace(Box::new(std::mem::take(self)));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(s)));
        *self = *s.engine.restore()?;
        match result {
            Ok(value) => Ok(value),
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
}
