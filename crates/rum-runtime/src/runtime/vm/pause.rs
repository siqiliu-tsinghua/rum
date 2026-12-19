//! A host debugger can interrupt a VM without granting guest I/O.
use super::{Engine, Session};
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
        self.debug.active_bytes
    }

    pub(in crate::runtime) fn memory_bytes(&self) -> usize {
        // One Arc<AtomicBool> and the monitor's retained event queue.
        let debug = &self.debug;
        debug
            .active_bytes
            .saturating_add(std::mem::size_of::<[usize; 3]>())
            .saturating_add(debug.monitor_events.capacity())
            .saturating_add(debug.bindings.bytes())
            .saturating_add(debug.test_observer_bytes())
    }

    // Layout inputs to the independent occurrence walk, not the maintained sum.
    #[cfg(test)]
    pub(in crate::runtime) fn storage_layout(&self) -> [(usize, usize); 3] {
        let d = &self.debug;
        [
            d.bindings.layout(),
            (d.monitor_events.capacity(), 1),
            (d.observers.capacity(), size_of::<super::oracle::Observer>()),
        ]
    }

    pub(super) fn enter_segment(&mut self, native_resume: bool) -> (Segment, Option<usize>) {
        let debug = &mut self.debug;
        let parent = debug.segment;
        debug.segment = if native_resume || parent != Segment::Idle {
            Segment::Native
        } else {
            Segment::Guest
        };
        (parent, debug.trace_depth.take())
    }

    pub(super) fn leave_segment(&mut self, (parent, depth): (Segment, Option<usize>)) {
        let debug = &mut self.debug;
        debug.segment = parent;
        debug.trace_depth = depth;
        debug.output_polls.set(0);
    }

    pub(super) fn output_cancelled(&mut self) {
        let debug = &mut self.debug;
        if debug.segment == Segment::Guest {
            debug
                .output_polls
                .set(super::machine::Machine::MAX_SIMPLE_RUN as u16);
        }
    }

    pub(super) fn within_output_interval(&self) -> bool {
        let debug = &self.debug;
        let left = debug.output_polls.get();
        if left == 0 || debug.segment != Segment::Guest || self.debugger_needs_turn() {
            return false;
        }
        debug.output_polls.set(left - 1);
        true
    }

    pub(super) fn pause_before_instruction(&mut self) -> bool {
        let debug = &mut self.debug;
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
        false
    }

    pub(super) fn debugger_unobserved(&self) -> bool {
        let d = &self.debug;
        !d.exported.get() && !d.paused && d.step.is_none() && !d.handle.0.load(Ordering::Acquire)
    }

    /// Return to the checked turn at this unissued PC. Host interruption
    /// precedes consuming a debugger request or spending a single step.
    pub(super) fn debugger_needs_turn(&self) -> bool {
        let debug = &self.debug;
        debug.segment != Segment::Native
            && (debug.handle.0.load(Ordering::Acquire) || debug.step.is_some())
    }

    pub(in crate::runtime) fn resume_step(&mut self, single: bool) {
        let debug = &mut self.debug;
        debug.paused = false;
        debug.step = single.then_some(1);
    }

    pub(super) fn parked(&mut self, input: bool) {
        let debug = &mut self.debug;
        debug.paused = !input;
        debug.step = None;
    }
}

impl Session {
    /// Returns this session's one-shot debugger trigger.
    pub fn vm_pause_handle(&self) -> Option<VmPauseHandle> {
        self.engine.debug.exported.set(true);
        Some(self.engine.debug.handle.clone())
    }

    /// Whether this session owns a host instruction pause.
    #[inline]
    pub fn vm_paused(&self) -> bool {
        self.engine.debug.paused && self.pending_suspension_generation().is_some()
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
            let debug = &mut session.engine.debug;
            debug.trace_depth = Some(depth);
        }
        if !session.monitor_callbacks_enabled || session.monitor_scopes.is_empty() {
            return Ok(false);
        }
        let debug = &mut session.engine.debug;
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
        let debug = &mut self.engine.debug;
        debug.monitor_events.clear();
    }

    pub(in crate::runtime) fn vm_trace_passes(&self) -> bool {
        self.tracing_enabled || (!self.monitor_scopes.is_empty() && self.monitor_callbacks_enabled)
    }

    pub(in crate::runtime) fn vm_monitor_event(&mut self, event: &crate::runtime::TraceEvent) {
        let debug = &mut self.engine.debug;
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
    }
}

impl Engine {
    pub(in crate::runtime) fn between_segments(&self) -> bool {
        self.debug.segment == Segment::Idle
    }

    pub(super) fn in_native_segment(&self) -> bool {
        self.debug.segment == Segment::Native
    }
}
