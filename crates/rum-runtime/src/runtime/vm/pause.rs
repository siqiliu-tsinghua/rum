//! A host debugger can interrupt a VM without granting guest I/O.
use super::{Engine, Session};
use crate::runtime::suspension::trace::FrameRootTrace;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// The queued-pause bit of a trigger word.
const PAUSE_LATCHED: u64 = 0b1;
/// The epoch occupies the bits above the latch, so a trigger word is
/// `(epoch << PAUSE_EPOCH_SHIFT) | PAUSE_LATCHED`.
const PAUSE_EPOCH_SHIFT: u32 = 1;

/// The shared state of the pause trigger. Epoch and latch share one word so
/// a stale clone can never interleave an epoch check with a latch store: the
/// latch only ever lands on the epoch its handle was minted in.
#[derive(Debug, Default)]
struct PauseTrigger {
    state: AtomicU64,
}

/// One-shot host breakpoint trigger. A request takes effect at an instruction
/// boundary in this VM. It grants no guest capability and consumes no input.
///
/// A handle belongs to the debugger epoch it was minted in. A terminal
/// cancellation or retirement closes that epoch, so clones handed out earlier
/// can never pause a later request; a pause already queued before the close
/// stays queued for the next request when the interrupt that terminated the
/// running request answered first. [`Session::vm_pause_handle`] always mints
/// from the current epoch.
#[derive(Clone, Debug, Default)]
pub struct VmPauseHandle {
    trigger: Arc<PauseTrigger>,
    epoch: u64,
}

impl VmPauseHandle {
    /// Stops at the next instruction boundary of the current debugger epoch.
    ///
    /// The latch lands only while this handle's epoch is still current: the
    /// epoch and the latch share one word, so after the epoch closes, later
    /// calls on this clone are inert.
    pub fn request_pause(&self) {
        let mut current = self.trigger.state.load(Ordering::Acquire);
        while current >> PAUSE_EPOCH_SHIFT == self.epoch {
            let latched = current | PAUSE_LATCHED;
            if latched == current {
                return;
            }
            match self.trigger.state.compare_exchange(
                current,
                latched,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(witnessed) => current = witnessed,
            }
        }
        // A closed epoch was observed: this clone went stale, and its signal
        // is dropped instead of pausing a later request.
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
    /// Traced roots a native handler or a drain holds in Rust locals across
    /// a synchronous nested guest call. Sweeps visit them; nothing else
    /// stores, prices or reads this stack.
    pub(super) lent_roots: Vec<Arc<dyn FrameRootTrace + Send + Sync>>,
    trigger: Arc<PauseTrigger>,
    exported: std::cell::Cell<bool>,
    step: Option<u8>,
    pub(super) active_bytes: usize,
    /// Native comparison storage and loader keys held across child VM refreshes.
    pub(super) native_storage_bytes: usize,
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
    #[cfg(feature = "test-continuation-slots")]
    pub(super) relation_events: Option<Vec<super::oracle::RelationEvent>>,
    /// Only during one First cursor transition or Part handler invocation.
    pub(super) selection: Option<super::machine::settled::Selection>,
}

impl DebugControl {
    #[cold]
    fn take_stop(&mut self, latched: bool) -> bool {
        if self.segment == Segment::Native {
            return false;
        }
        if latched
            && self
                .trigger
                .state
                .fetch_and(!PAUSE_LATCHED, Ordering::AcqRel)
                & PAUSE_LATCHED
                != 0
        {
            return true;
        }
        if let Some(remaining) = &mut self.step {
            if *remaining == 0 {
                return true;
            }
            *remaining -= 1;
        }
        false
    }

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
}

impl Session {
    /// Publish a native holder's traced roots for any sweep triggered by the
    /// synchronous nested guest call in `run`. The holder keeps its own state
    /// in a Rust local the collector cannot walk; only a traced clone of its
    /// `Arc` is stored, never the holder. The slot is released before `run`'s
    /// outcome returns, including on a panic, so the caller's `Arc` is unique
    /// again once this method returns.
    #[doc(hidden)]
    pub fn with_lent_frame_roots<T, R>(
        &mut self,
        roots: &Arc<R>,
        run: impl FnOnce(&mut Session) -> T,
    ) -> T
    where
        R: FrameRootTrace + Send + Sync + 'static,
    {
        let lent: Arc<dyn FrameRootTrace + Send + Sync> = roots.clone();
        let debug = &mut self.engine.debug;
        debug.lent_roots.push(lent);
        // The retained slot capacity belongs to the engine's maintained
        // contribution; reconcile it at this mutation boundary, before any
        // guest call can observe the total.
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::VmExecution);
        let outcome = catch_unwind(AssertUnwindSafe(|| run(self)));
        let released = self.engine.debug.lent_roots.pop();
        debug_assert!(released.is_some(), "lent roots stack must be balanced");
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::VmExecution);
        match outcome {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    /// Release the lent-root stack's backing once a retirement drain has
    /// finished with it. The stack is always empty at this point; keeping the
    /// first allocation would retain a charge for a request that no longer
    /// holds any lent root. The native lending paths reuse the allocation
    /// across their synchronous nested calls and never run on this cold
    /// path, so they pay no release cost.
    pub(in crate::runtime) fn release_lent_root_slots(&mut self) {
        let released = {
            let debug = &mut self.engine.debug;
            if debug.lent_roots.is_empty() && debug.lent_roots.capacity() != 0 {
                debug.lent_roots = Vec::new();
                true
            } else {
                false
            }
        };
        if released {
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::VmExecution,
            );
        }
    }
}

impl Engine {
    /// Closes the debugger epoch of a request terminally retired through an
    /// abandonment drain.
    ///
    /// The queued pre-arm dies with the aborted request — a pause latched
    /// while it was parked must neither stop the retirement's cleanups nor
    /// outlive the request into a later one — together with any remaining
    /// step and the paused flag, all before the first drain runs. The epoch
    /// and the latch move in one word, so clones handed out so far can never
    /// land a signal on the new epoch.
    pub(in crate::runtime) fn close_debugger_epoch(&mut self) {
        let debug = &mut self.debug;
        let current = debug.trigger.state.load(Ordering::Acquire);
        let closed = ((current >> PAUSE_EPOCH_SHIFT) + 1) << PAUSE_EPOCH_SHIFT;
        debug.trigger.state.store(closed, Ordering::Release);
        debug.step = None;
        debug.paused = false;
    }

    /// Ends the debugger epoch of a request whose cancellation terminated it
    /// while it was executing.
    ///
    /// Clones handed out so far go inert for later requests, but a pause
    /// already queued stays queued: the interrupt that terminated the
    /// running request answered first, and the stop remains owed to the next
    /// request. The latch keeps its bit through the bump; a racing pause
    /// that latches concurrently is preserved by the retry.
    pub(in crate::runtime) fn seal_debugger_epoch(&mut self) {
        let debug = &mut self.debug;
        let mut current = debug.trigger.state.load(Ordering::Acquire);
        loop {
            let sealed = current + (1 << PAUSE_EPOCH_SHIFT);
            match debug.trigger.state.compare_exchange(
                current,
                sealed,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(witnessed) => current = witnessed,
            }
        }
    }
}

/// The debugger stop state an abandonment drain must not disturb.
pub(in crate::runtime) struct SavedDebuggerStops {
    trigger: Arc<PauseTrigger>,
    step: Option<u8>,
    paused: bool,
}

impl Engine {
    /// Masks debugger stops for an abandonment drain: its guest cleanups must
    /// not stop at a latch, take a step debit, or park a cleanup VM behind the
    /// response. The swap keeps every clone signalling the saved trigger, so
    /// a pause requested during the drain coalesces into the caller's
    /// pending latch and is owed at its next boundary.
    pub(in crate::runtime) fn mask_debugger_stops(&mut self) -> SavedDebuggerStops {
        let debug = &mut self.debug;
        SavedDebuggerStops {
            trigger: std::mem::replace(&mut debug.trigger, Arc::new(PauseTrigger::default())),
            step: debug.step.take(),
            paused: debug.paused,
        }
    }

    /// Restores the state a drain masked. After a terminal close this is the
    /// closed state itself, so the close stays permanent; a continuing caller
    /// gets its exact latch, remaining step — `Some(0)` still owes a stop —
    /// and paused flag back, delivering the owed stop at its next boundary.
    pub(in crate::runtime) fn restore_debugger_stops(&mut self, saved: SavedDebuggerStops) {
        let debug = &mut self.debug;
        debug.trigger = saved.trigger;
        debug.step = saved.step;
        debug.paused = saved.paused;
    }

    pub(in crate::runtime) fn memory_bytes(&self) -> usize {
        // The pause trigger's shared cell (one packed epoch/latch word) and
        // the monitor's retained event queue. Lent root slots are control
        // storage only; each traced payload belongs to its lending owner.
        let debug = &self.debug;
        let mut active = debug.active_bytes;
        self.visit_unmetered_loaders(|loader| {
            active = active.saturating_add(loader.native_key_bytes());
        });
        active
            .saturating_add(debug.native_storage_bytes)
            .saturating_add(std::mem::size_of::<[usize; 3]>())
            .saturating_add(debug.monitor_events.capacity())
            .saturating_add(debug.bindings.bytes())
            .saturating_add(
                debug
                    .lent_roots
                    .capacity()
                    .saturating_mul(size_of::<Arc<dyn FrameRootTrace + Send + Sync>>()),
            )
            .saturating_add(debug.test_observer_bytes())
    }

    // Layout inputs to the independent occurrence walk, not the maintained sum.
    #[cfg(test)]
    pub(in crate::runtime) fn storage_layout(&self) -> [(usize, usize); 5] {
        let d = &self.debug;
        [
            d.bindings.layout(),
            (d.native_storage_bytes, 1),
            (d.monitor_events.capacity(), 1),
            (
                d.lent_roots.capacity(),
                size_of::<Arc<dyn FrameRootTrace + Send + Sync>>(),
            ),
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

    // Keep unarmed hosted instructions in the interpreter loop. Observe
    // the latch once, then consume that observation before a step debit.
    #[inline]
    pub(super) fn pause_before_instruction(&mut self) -> bool {
        let debug = &mut self.debug;
        let latched = debug.trigger.state.load(Ordering::Acquire) & PAUSE_LATCHED != 0;
        (latched | debug.step.is_some()) && debug.take_stop(latched)
    }

    pub(super) fn debugger_unobserved(&self) -> bool {
        let d = &self.debug;
        !d.exported.get()
            && !d.paused
            && d.step.is_none()
            && d.trigger.state.load(Ordering::Acquire) & PAUSE_LATCHED == 0
    }

    /// Return to the checked turn at this unissued PC. Host interruption
    /// precedes consuming a debugger request or spending a single step.
    pub(super) fn debugger_needs_turn(&self) -> bool {
        let debug = &self.debug;
        debug.segment != Segment::Native
            && (debug.trigger.state.load(Ordering::Acquire) & PAUSE_LATCHED != 0
                || debug.step.is_some())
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
    ///
    /// The handle is minted from the current debugger epoch. A terminal
    /// cancellation or retirement closes the retiring request's epoch, so a
    /// handle obtained before that close can never pause a later request;
    /// call this again to debug the next request. Export is sticky for the
    /// session's lifetime.
    pub fn vm_pause_handle(&self) -> Option<VmPauseHandle> {
        self.engine.debug.exported.set(true);
        let debug = &self.engine.debug;
        Some(VmPauseHandle {
            trigger: Arc::clone(&debug.trigger),
            epoch: debug.trigger.state.load(Ordering::Relaxed) >> PAUSE_EPOCH_SHIFT,
        })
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
