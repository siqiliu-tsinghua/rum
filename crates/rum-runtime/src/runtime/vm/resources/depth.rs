//! Two distinct limits: logical evaluation depth and the calibrated VM
//! budget. Neither measures physical stack space. The emitter, native ABI
//! and every resume poll the actual thread stack independently.
use super::super::{frames::Frame, machine::Machine};
use crate::runtime::{EvalError, NATIVE_STACK_DEPTH_POLL_STRIDE, Session, expr_as_symbol};
use rum_core::{Expr, Symbol};
use std::cell::Cell;

// The staged call/body calibration, in bytes per evaluation level. Sample
// at the same stride as the native evaluator. The interpreter's cursors and
// argument buffers do not each consume a fresh evaluation level.
const LEVEL_BYTES: usize = if cfg!(debug_assertions) {
    37 * 512
} else {
    14 * 512
};
// A pending inline argument has no dispatched builtin or RHS frame.
// Measured nested argument descent is 11.5 KiB (debug), 4.6 KiB (opt).
const ARGUMENT_BYTES: usize = if cfg!(debug_assertions) {
    23 * 512
} else {
    9 * 512
};
const ENTRY_BYTES: usize = 9 * 1024;

thread_local! {
    // Only the outer, currently executing guest and its published caller
    // depth. No addresses, sessions or suspended state cross a thread hop.
    static GUEST: Cell<(usize, usize)> = const { Cell::new((0,0)) };
}

pub(in crate::runtime::vm) struct StackEntry((usize, usize));

impl StackEntry {
    pub(in crate::runtime::vm) fn enter() -> Self {
        let pair = GUEST.get();
        GUEST.set((pair.1, pair.1));
        Self(pair)
    }
}

impl Drop for StackEntry {
    fn drop(&mut self) {
        GUEST.set(self.0);
    }
}

#[derive(Default)]
struct Levels {
    logical: usize,
    calls: usize,
    arguments: usize,
}

impl Levels {
    fn bytes(&self, levels: usize) -> usize {
        let arguments = self.arguments.min(levels);
        (levels - arguments)
            .saturating_mul(LEVEL_BYTES)
            .saturating_add(arguments.saturating_mul(ARGUMENT_BYTES))
    }
}

#[inline(always)]
pub(in crate::runtime::vm) fn enclosing_guest() -> usize {
    GUEST.get().0
}

#[inline]
pub(in crate::runtime::vm) fn native_frames_limit(
    native_stack_limit: usize,
    enclosing: usize,
) -> Option<usize> {
    native_stack_limit
        .checked_sub(enclosing)
        .and_then(|value| value.checked_sub(ENTRY_BYTES))
        .map(|value| value / LEVEL_BYTES)
}

impl Machine {
    #[inline]
    pub(in crate::runtime::vm) fn check_stack_at(
        &self,
        s: &Session,
        frames: usize,
    ) -> Result<(), EvalError> {
        self.check_stack_with_outer(s, frames, GUEST.get().0)
    }

    #[inline]
    pub(in crate::runtime::vm) fn check_stack_with_outer(
        &self,
        s: &Session,
        frames: usize,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        let base = self.outer_depth(s);
        let limits = &s.resource_limits;
        let observed = (self.program.tracing
            || s.tracing_enabled
            || (!s.monitor_scopes.is_empty() && s.monitor_callbacks_enabled))
            && s.print_sink.is_some();
        if !observed {
            // A conservative upper bound can prove admission, never refusal.
            let bound = self
                .frame_bound
                .saturating_add(frames.saturating_sub(self.frames.len()));
            if base <= limits.recursion_limit
                && bound <= limits.recursion_limit - base
                && native_frames_limit(limits.native_stack_limit, enclosing)
                    .is_some_and(|limit| bound <= limit)
            {
                return Ok(());
            }
        }
        self.check_stack_slow(s, frames, base, enclosing)
    }

    /// Fast path for the run loop, which checks the current frame stack and
    /// passes a precomputed native-stack frame ceiling.
    #[inline]
    pub(in crate::runtime::vm) fn check_stack_run(
        &self,
        s: &Session,
        enclosing: usize,
        native_frames: Option<usize>,
    ) -> Result<(), EvalError> {
        let base = self.outer_depth(s);
        let limits = &s.resource_limits;
        let observed = (self.program.tracing
            || s.tracing_enabled
            || (!s.monitor_scopes.is_empty() && s.monitor_callbacks_enabled))
            && s.print_sink.is_some();
        if !observed
            && base <= limits.recursion_limit
            && self.frame_bound <= limits.recursion_limit - base
            && native_frames.is_some_and(|limit| self.frame_bound <= limit)
        {
            return Ok(());
        }
        self.check_stack_slow(s, self.frames.len(), base, enclosing)
    }

    #[cold]
    #[inline(never)]
    fn check_stack_slow(
        &self,
        s: &Session,
        frames: usize,
        base: usize,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        let limits = &s.resource_limits;
        let levels = self.live_levels();
        let extra = frames.saturating_sub(self.frames.len());
        let logical = base.saturating_add(levels.logical).saturating_add(extra);
        if logical > limits.recursion_limit {
            return Err(EvalError::RecursionLimitExceeded {
                limit: limits.recursion_limit,
            });
        }
        let calls = levels.calls.saturating_add(extra);
        let entered = calls.saturating_sub(1);
        let sampled = entered - entered % NATIVE_STACK_DEPTH_POLL_STRIDE;
        let limit = limits.native_stack_limit;
        if sampled > 0
            && enclosing
                .saturating_add(levels.bytes(sampled))
                .saturating_add(ENTRY_BYTES)
                > limit
        {
            return Err(EvalError::StackLimitExceeded { limit });
        }
        if s.print_sink.is_some() && extra == 0 {
            GUEST.set((enclosing, enclosing.saturating_add(levels.bytes(calls))));
        }
        Ok(())
    }

    /// A host callback can enter another session on this thread. A loan
    /// back to the same machine already contains these frames.
    pub(in crate::runtime::vm) fn publish_caller(&self) {
        let outer = GUEST.get().0;
        let levels = self.live_levels();
        GUEST.set((outer, outer.saturating_add(levels.bytes(levels.calls))));
    }

    /// Publish the caller depth before a direct handler can invoke the host
    /// print sink without passing through the native ABI.
    #[inline]
    pub(in crate::runtime::vm) fn publish_output_caller(&self, s: &Session, name: Symbol) {
        if s.print_sink.is_some() && matches!(name.name(), "Print" | "Echo") {
            self.publish_caller();
        }
    }

    #[inline(never)]
    fn live_levels(&self) -> Levels {
        let mut levels = Levels::default();
        for (i, frame) in self.frames.iter().enumerate() {
            let leaf = i + 1 == self.frames.len();
            let Frame::Code(code) = frame else {
                let entered = match frame {
                    Frame::GuardedScalar(_) => 2,
                    Frame::Literal(_) => 1,
                    Frame::Reconstruct(_) if leaf => 1,
                    _ => 0,
                };
                levels.logical += entered;
                levels.calls += entered;
                continue;
            };
            let block = &self.program.blocks[code.block];
            // A delayed own value has both a symbol lookup and a retained
            // RHS evaluation. A delegated call stage shares its source.
            let delayed = code.catch_return
                && block
                    .completions
                    .last()
                    .is_some_and(|(_, _, h)| expr_as_symbol(&h.expr).is_some());
            let root = usize::from(!code.delegated) + usize::from(delayed);
            levels.logical += root;
            levels.calls += root;
            let mut inline = 0;
            let first = block
                .sources
                .partition_point(|(_, end, _)| *end <= code.last_pc);
            for (start, end, source) in &block.sources[first..] {
                if *start > code.last_pc {
                    continue;
                }
                inline += 1;
                // Inert nested user operands are prepared on the explicit
                // operand stack. Only their actual application enters a call.
                if *end == code.last_pc + 1 {
                    levels.calls += 1;
                } else if matches!(source,Expr::Call{head,..} if expr_as_symbol(head).is_some_and(|n| n.is_system()))
                {
                    levels.calls += 1;
                    levels.arguments += 1;
                }
            }
            if leaf {
                inline = inline.max(block.operand_depths.get(code.last_pc).copied().unwrap_or(0));
            }
            levels.logical += inline;
        }
        levels
    }
}
