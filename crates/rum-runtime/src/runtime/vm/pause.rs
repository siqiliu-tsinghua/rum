//! A host debugger can interrupt a VM without granting guest I/O.
use super::{Engine, Mode, Session};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// One-shot host breakpoint trigger. A request takes effect at an instruction
/// boundary in this VM. It grants no guest capability and consumes no input.
#[derive(Clone, Debug, Default)]
pub struct VmPauseHandle(Arc<AtomicBool>);

impl VmPauseHandle {
    /// Stops at the next instruction boundary.
    pub fn request_pause(&self) {
        self.0.store(true, Ordering::Release);
    }
}

// A synchronous Rust instruction can re-enter the VM to read an option.
// Its Rust caller can freeze at input. Until then the host steps the whole
// native instruction. Interrupt and deadline checks still run in the child.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Segment {
    #[default]
    Idle,
    Guest,
    Native,
}

#[derive(Default)]
pub(super) struct DebugControl {
    pub(super) bindings: super::routes::Bindings,
    /// Populated only inside a synchronous argument validator. Always
    /// empty on a guest turn, including after a panic in the validator.
    pub(super) option_plan: Option<Box<super::reconstruct::library::Plan>>,
    /// The one machine, lent to a synchronous downstream handler. Its
    /// allocation and roots remain part of active_bytes during the loan.
    pub(super) native: Option<Box<super::machine::Machine>>,
    /// Roots excluded from low-level evaluation during an independent
    /// request, retirement drain or collection at Module exit.
    pub(super) displaced: Option<Box<super::machine::Machine>>,
    handle: VmPauseHandle,
    exported: std::cell::Cell<bool>,
    step: Option<u8>,
    pub(super) active_bytes: usize,
    paused: bool,
    // Cancellation requested from inside an output callback belongs to
    // the current guest poll interval. Never carry it across a segment.
    output_polls: std::cell::Cell<u16>,
    segment: Segment,
    monitor_events: std::collections::VecDeque<bool>,
    // Projected cycle stack for this traced turn only. Never a saved
    // evaluation level or an extra root in the session.
    pub(super) trace_depth: Option<usize>,
    #[cfg(any(test, feature = "test-continuation-slots"))]
    pub(super) observers: Vec<super::oracle::Observer>,
}

impl DebugControl {
    fn test_observer_bytes(&self) -> usize {
        #[cfg(any(test, feature = "test-continuation-slots"))]
        {
            self.observers.capacity() * size_of::<super::oracle::Observer>()
        }
        #[cfg(not(any(test, feature = "test-continuation-slots")))]
        {
            0
        }
    }
}

impl Engine {
    pub(in crate::runtime) fn active_bytes(&self) -> usize {
        if let Mode::Vm(debug) = &self.mode {
            return debug.active_bytes;
        }
        0
    }

    pub(in crate::runtime) fn memory_bytes(&self) -> usize {
        // One Arc<AtomicBool> and the monitor's retained event queue.
        match &self.mode {
            Mode::Vm(debug) => debug
                .active_bytes
                .saturating_add(std::mem::size_of::<[usize; 3]>())
                .saturating_add(debug.monitor_events.capacity())
                .saturating_add(debug.bindings.bytes())
                .saturating_add(debug.test_observer_bytes()),
            Mode::Walker => 0,
        }
    }

    // Layout inputs to the independent occurrence walk, not the maintained sum.
    #[cfg(test)]
    pub(in crate::runtime) fn storage_layout(&self) -> [(usize, usize); 3] {
        match &self.mode {
            Mode::Vm(d) => [
                d.bindings.layout(),
                (d.monitor_events.capacity(), 1),
                (d.observers.capacity(), size_of::<super::oracle::Observer>()),
            ],
            Mode::Walker => [(0, 0); 3],
        }
    }

    pub(super) fn enter_segment(&mut self, native_resume: bool) -> (Segment, Option<usize>) {
        let Mode::Vm(debug) = &mut self.mode else {
            return (Segment::Idle, None);
        };
        let parent = debug.segment;
        debug.segment = if native_resume || parent != Segment::Idle {
            Segment::Native
        } else {
            Segment::Guest
        };
        (parent, debug.trace_depth.take())
    }

    pub(super) fn leave_segment(&mut self, (parent, depth): (Segment, Option<usize>)) {
        if let Mode::Vm(debug) = &mut self.mode {
            debug.segment = parent;
            debug.trace_depth = depth;
            debug.output_polls.set(0);
        }
    }

    pub(super) fn output_cancelled(&mut self) {
        if let Mode::Vm(debug) = &mut self.mode {
            if debug.segment == Segment::Guest {
                debug
                    .output_polls
                    .set(super::machine::Machine::MAX_SIMPLE_RUN as u16);
            }
        }
    }

    pub(super) fn within_output_interval(&self) -> bool {
        let Mode::Vm(debug) = &self.mode else {
            return false;
        };
        let left = debug.output_polls.get();
        if left == 0 || debug.segment != Segment::Guest || self.debugger_needs_turn() {
            return false;
        }
        debug.output_polls.set(left - 1);
        true
    }

    pub(super) fn pause_before_instruction(&mut self) -> bool {
        if let Mode::Vm(debug) = &mut self.mode {
            if debug.handle.0.load(Ordering::Acquire)
                && debug.segment != Segment::Native
                && debug.handle.0.swap(false, Ordering::AcqRel)
            {
                return true;
            }
            if let Some(remaining) = &mut debug.step {
                if debug.segment == Segment::Native {
                    return false;
                }
                if *remaining == 0 {
                    return true;
                }
                *remaining -= 1;
            }
        }
        false
    }

    pub(super) fn debugger_unobserved(&self) -> bool {
        matches!(&self.mode, Mode::Vm(d) if !d.exported.get() && !d.paused
            && d.step.is_none() && !d.handle.0.load(Ordering::Acquire))
    }

    /// Return to the checked turn at this unissued PC. Host interruption
    /// precedes consuming a debugger request or spending a single step.
    pub(super) fn debugger_needs_turn(&self) -> bool {
        matches!(&self.mode, Mode::Vm(debug) if debug.segment != Segment::Native
            && (debug.handle.0.load(Ordering::Acquire) || debug.step.is_some()))
    }

    pub(in crate::runtime) fn resume_step(&mut self, single: bool) {
        if let Mode::Vm(debug) = &mut self.mode {
            debug.paused = false;
            debug.step = single.then_some(1);
        }
    }

    pub(super) fn parked(&mut self, input: bool) {
        if let Mode::Vm(debug) = &mut self.mode {
            debug.paused = !input;
            debug.step = None;
        }
    }
}

impl Session {
    /// Returns the debugger trigger for this VM, or `None` on a legacy walker.
    pub fn vm_pause_handle(&self) -> Option<VmPauseHandle> {
        match &self.engine.mode {
            Mode::Vm(debug) => {
                debug.exported.set(true);
                Some(debug.handle.clone())
            }
            Mode::Walker => None,
        }
    }

    /// Whether this session owns a host instruction pause.
    #[inline]
    pub fn vm_paused(&self) -> bool {
        if let Mode::Vm(debug) = &self.engine.mode {
            return debug.paused && self.pending_suspension_generation().is_some();
        }
        false
    }
}

impl super::machine::Machine {
    #[cold]
    pub(super) fn dispatch_monitor_event(
        &mut self,
        session: &mut Session,
    ) -> Result<bool, super::EvalError> {
        self.materialize_guarded_scalar();
        if session.tracing_enabled {
            let depth = self.trace_depth(session);
            if let Mode::Vm(debug) = &mut session.engine.mode {
                debug.trace_depth = Some(depth);
            }
        }
        if !session.monitor_callbacks_enabled || session.monitor_scopes.is_empty() {
            return Ok(false);
        }
        let Mode::Vm(debug) = &mut session.engine.mode else {
            return Ok(false);
        };
        let Some(event) = debug.monitor_events.pop_front() else {
            return Ok(false);
        };
        let Some(next) = crate::runtime::debug_tools::VmMonitorEvent::start(session, event) else {
            return Ok(false);
        };
        self.scope_step(session, next)?;
        Ok(true)
    }
}

impl Session {
    pub(in crate::runtime) fn clear_vm_monitor_events(&mut self) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            debug.monitor_events.clear();
        }
    }

    pub(in crate::runtime) fn vm_trace_passes(&self) -> bool {
        self.tracing_enabled || (!self.monitor_scopes.is_empty() && self.monitor_callbacks_enabled)
    }

    pub(in crate::runtime) fn vm_monitor_event(
        &mut self,
        event: &crate::runtime::TraceEvent,
    ) -> bool {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            if !self.monitor_scopes.is_empty()
                && self.monitor_callbacks_enabled
                && !self.abandonment_active
            {
                let capacity = debug.monitor_events.capacity();
                debug.monitor_events.push_back(matches!(
                    event,
                    crate::runtime::TraceEvent::EvaluationPass { .. }
                ));
                if debug.monitor_events.capacity() != capacity {
                    self.refresh_memory_owner(
                        crate::runtime::debug_tools::resources::MemoryOwner::VmExecution,
                    );
                }
            }
            return true;
        }
        false
    }
}
