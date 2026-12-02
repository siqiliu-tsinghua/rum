//! A host debugger can interrupt an opt-in VM without granting guest I/O.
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

#[derive(Default)]
pub(super) struct DebugControl {
    handle: VmPauseHandle,
    step: Option<u8>,
    pub(super) active_bytes: usize,
    paused: bool,
}

impl Engine {
    pub(in crate::runtime) fn active_bytes(&self) -> usize {
        if let Mode::Vm(debug) = &self.mode {
            return debug.active_bytes;
        }
        0
    }

    pub(in crate::runtime) fn memory_bytes(&self) -> usize {
        // One Arc<AtomicBool> in the debugger control.
        match &self.mode {
            Mode::Vm(debug) => debug
                .active_bytes
                .saturating_add(std::mem::size_of::<[usize; 3]>()),
            Mode::Walker => 0,
        }
    }

    pub(super) fn pause_before_instruction(&mut self) -> bool {
        if let Mode::Vm(debug) = &mut self.mode {
            if debug.handle.0.load(Ordering::Acquire)
                && debug.handle.0.swap(false, Ordering::AcqRel)
            {
                return true;
            }
            if let Some(remaining) = &mut debug.step {
                if *remaining == 0 {
                    return true;
                }
                *remaining -= 1;
            }
        }
        false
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
    /// Returns the debugger trigger for an opt-in VM.
    pub fn vm_pause_handle(&self) -> Option<VmPauseHandle> {
        match &self.engine.mode {
            Mode::Vm(debug) => Some(debug.handle.clone()),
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
