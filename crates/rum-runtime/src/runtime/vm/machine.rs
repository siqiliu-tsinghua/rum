//! The host input boundary owns one machine. Normal returns, calls and
//! traversal callbacks run in a loop over the machine's two stacks.

mod handoff;
mod levels;
mod meter;

use super::bytecode::Program;
use super::error;
use super::frames::{Code, Frame};
use super::resources::poll_interrupt;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session};
use rum_core::{Expr, Symbol};

pub(super) mod guarded_scalar;
mod instructions;
pub(in crate::runtime::vm) mod native;
#[cfg(test)]
pub(in crate::runtime) mod probe;
mod run;

pub(in crate::runtime) fn evaluate(session: &mut Session, expr: Expr) -> Result<Expr, EvalError> {
    poll_interrupt(session)?;
    if let Some(caller) = session.engine.take_native() {
        return caller.evaluate_child(session, expr);
    }
    let _execution = crate::runtime::profiling::logical::ExecutionScope::enter(session);
    let machine = Machine::new(session, expr)?;
    // Resuming a native return slot can itself read another guest option.
    let native_resume = session.resuming_suspension.is_some();
    machine.drive_segment(session, None, native_resume, 0)
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Machine {
    pub(in crate::runtime) program: Program,
    pub(in crate::runtime) frames: Vec<Frame>,
    /// Maintained per-frame stack-check bounds, parallel to `frames`.
    pub(super) frame_weights: Vec<usize>,
    /// Maintained sum of per-frame stack-check bounds; see `frame_weight`.
    pub(super) frame_bound: usize,
    pub(in crate::runtime) values: Vec<Expr>,
    /// Active symbol evaluations retain their entry epoch through host pauses.
    pub(super) active_evaluations: super::cycles::Active,
    /// Immediate own values verified symbol-free, with the generation and the
    /// attribute revision that made the verdict valid.
    pub(super) closed_own_values: Vec<(Symbol, u64, u64)>,
    pub(super) state: Option<Box<State>>,
}

/// Optional owners which survive a segment. Keep this cold allocation out
/// of the layout of every frame and of the ordinary unarmed interpreter.
#[derive(Default, rum_derive::FrameRootTrace)]
pub(super) struct State {
    /// Link between distinct public requests, never a guest return edge.
    /// Present only while the caller is displaced in the engine.
    displaced: Option<Box<Machine>>,
    pub(super) meter: Option<meter::Meter>,
    pub(super) returns: Vec<levels::Return>,
    pub(super) profile: Option<Box<super::profile::Parked>>,
}

impl Machine {
    pub(super) fn take_profile(&mut self) -> Option<Box<super::profile::Parked>> {
        self.state.as_mut()?.profile.take()
    }
    pub(in crate::runtime) fn new(session: &Session, expr: Expr) -> Result<Self, EvalError> {
        if session.resource_limits.evaluation_pass_limit == 0 {
            return Err(EvalError::EvaluationPassLimitExceeded { limit: 0 });
        }
        let program = Program::compile(session, &expr)?;
        let root = Code::new(
            program.entry,
            0,
            Vec::new(),
            program.tracing.then_some(expr),
        );
        let frame_bound = 2usize.saturating_add(program.blocks[root.block].depth_width);
        Ok(Self {
            program,
            frames: vec![Frame::Code(root)],
            frame_weights: vec![frame_bound],
            frame_bound,
            values: Vec::new(),
            active_evaluations: Default::default(),
            closed_own_values: Vec::new(),
            state: None,
        })
    }

    /// Conservative per-frame logical depth bound. Matches `live_levels`
    /// roots and inline sources, counting every Reconstruct frame as a leaf.
    #[inline(always)]
    pub(in crate::runtime::vm) fn frame_weight(&self, frame: &Frame) -> usize {
        match frame {
            Frame::Code(code) => self
                .program
                .blocks
                .get(code.block)
                .map_or(2, |block| 2usize.saturating_add(block.depth_width)),
            Frame::GuardedScalar(_) => 2,
            Frame::Literal(_) | Frame::Reconstruct(_) => 1,
            _ => 0,
        }
    }

    #[inline(always)]
    pub(in crate::runtime::vm) fn push_frame(&mut self, frame: Frame) {
        let weight = self.frame_weight(&frame);
        self.frame_bound = self.frame_bound.saturating_add(weight);
        self.frame_weights.push(weight);
        self.frames.push(frame);
    }

    #[inline(always)]
    pub(in crate::runtime::vm) fn pop_frame(&mut self) -> Option<Frame> {
        let frame = self.frames.pop()?;
        let weight = self.frame_weights.pop().unwrap_or(0);
        self.frame_bound = self.frame_bound.saturating_sub(weight);
        Some(frame)
    }

    pub(in crate::runtime::vm) fn truncate_frames(&mut self, len: usize) {
        while self.frames.len() > len {
            if self.frames.pop().is_some() {
                let weight = self.frame_weights.pop().unwrap_or(0);
                self.frame_bound = self.frame_bound.saturating_sub(weight);
            }
        }
    }

    #[cfg(test)]
    pub(in crate::runtime::vm) fn clear_frames(&mut self) {
        self.frames.clear();
        self.frame_weights.clear();
        self.frame_bound = 0;
    }

    #[cfg(test)]
    pub(in crate::runtime::vm) fn resize_frames_with(
        &mut self,
        len: usize,
        mut frame: impl FnMut() -> Frame,
    ) {
        while self.frames.len() > len {
            let _ = self.pop_frame();
        }
        while self.frames.len() < len {
            self.push_frame(frame());
        }
    }

    #[cfg(test)]
    pub(in crate::runtime) fn replace_frames(&mut self, frames: Vec<Frame>) {
        self.frames.clear();
        self.frame_weights.clear();
        self.frame_bound = 0;
        for frame in frames {
            self.push_frame(frame);
        }
    }

    #[cfg(test)]
    pub(super) fn drive(self, session: &mut Session) -> Result<Expr, EvalError> {
        self.drive_after_wake(session, None, 0)
    }

    pub(super) fn drive_after_wake(
        self,
        session: &mut Session,
        wake_error: Option<EvalError>,
        floor: usize,
    ) -> Result<Expr, EvalError> {
        let _execution = crate::runtime::profiling::logical::ExecutionScope::enter(session);
        self.drive_segment(session, wake_error, false, floor)
    }

    fn drive_segment(
        mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
        native_resume: bool,
        floor: usize,
    ) -> Result<Expr, EvalError> {
        let parent = session.engine.enter_segment(native_resume);
        // An explicit resume from a callback runs the already published
        // owner, not a low-level child of the borrowing native handler.
        let caller = session.engine.displace_native();
        let active = session.engine.active_bytes();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_after_wake(session, wake_error, floor)
        }));
        session.engine.leave_segment(parent);
        if caller {
            session.engine.restore_native()?;
        }
        let outcome = match outcome {
            Ok(result) => result,
            Err(payload) => {
                self.restore_panicked_scopes(session, floor);
                if !native_resume {
                    session.disarm_panicked_vm();
                }
                if session.abandonment_active {
                    session.unwind_vm_worklist(None);
                }
                session.set_vm_active_bytes(active);
                std::panic::resume_unwind(payload)
            }
        };
        if let Some(meter) = self.state.as_mut().and_then(|s| s.meter.as_mut()) {
            meter.park();
        }
        if matches!(outcome, Err(crate::suspended_request_error!(EvalError))) {
            let input = matches!(outcome, Err(EvalError::InputRequired { .. }));
            session.engine.parked(input);
            if !input {
                let prefix = self.project_levels(session);
                session.begin_vm_pause();
                self.restore_prefix(session, prefix, true);
            }
            #[cfg(any(test, feature = "test-continuation-slots"))]
            let listeners = if input {
                self.input_listeners(session, 0)
            } else {
                Vec::new()
            };
            self.park_segment(session, input, floor)?;
            #[cfg(any(test, feature = "test-continuation-slots"))]
            if let Err(EvalError::InputRequired { request }) = &outcome {
                for key in listeners {
                    session.vm_observe_input(
                        key,
                        request,
                        #[cfg(test)]
                        None,
                    );
                }
            }
            return outcome;
        }
        if floor != 0 {
            self.deliver_parent(session, floor)?;
        } else if parent.0 == super::pause::Segment::Idle && !native_resume {
            session.engine.resume_step(false);
        }
        outcome
    }

    #[cfg(test)]
    pub(in crate::runtime) fn run_until_input(
        &mut self,
        session: &mut Session,
    ) -> Result<Expr, EvalError> {
        self.run_after_wake(session, None, 0)
    }

    fn run_after_wake(
        &mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
        floor: usize,
    ) -> Result<Expr, EvalError> {
        let _stack = super::resources::StackEntry::enter();
        let mut profile = super::profile::Active::resume(self.take_profile());
        let result = match wake_error {
            Some(error) => self.raise(session, error, &mut profile),
            None => Ok(()),
        }
        .and_then(|()| {
            self.run_segment(session, &mut profile, session.engine.active_bytes(), floor)
        });
        if matches!(result, Err(crate::suspended_request_error!(EvalError))) {
            self.materialize_guarded_scalar();
            self.park_profile(
                &mut profile,
                matches!(result, Err(EvalError::InputRequired { .. })),
            );
        } else if floor != 0 {
            // The native consumer runs before these caller records close.
            // Handoff is not a new input pause.
            self.park_profile(&mut profile, false);
        }
        result
    }

    fn run_segment(
        &mut self,
        session: &mut Session,
        profile: &mut super::profile::Active,
        active: usize,
        floor: usize,
    ) -> Result<Expr, EvalError> {
        let mut result = self.run(session, active, profile);
        while let Err(err) = result {
            if let EvalError::InputRequired { request } = &err {
                match self.retire_child(session, request, profile, floor) {
                    Ok(true) => {
                        result = self.run(session, active, profile);
                        continue;
                    }
                    Err(e) => {
                        result = Err(e);
                        continue;
                    }
                    Ok(false) => (),
                }
            }
            if matches!(err, crate::suspended_request_error!(EvalError)) {
                result = Err(err);
                break;
            }
            match self.raise(session, err, profile) {
                Ok(()) => result = self.run(session, active, profile),
                Err(err) => {
                    result = Err(err);
                    break;
                }
            }
        }
        session.set_vm_active_bytes(active);
        result
    }

    /// In particular a native callback can re-register a parent while its
    /// Prepared/Reconstruct/Each driver is waiting for the child's answer.
    /// A synchronous cursor drive can call back into the session. Its answer
    /// or requested child must not use a route withdrawn by that callback.
    fn after_advance(
        s: &mut Session,
        step: super::feedback::Step,
        parents: &[Frame],
        blocks: &[super::bytecode::Block],
        at: super::bytecode::Stamp,
        #[cfg(test)] listener: Option<super::oracle::Key>,
    ) -> Result<super::feedback::Step, EvalError> {
        if at != super::bytecode::Stamp::new(s) {
            Self::check_waiting(parents, blocks, s)?;
        }
        #[cfg(test)]
        if let (Some(key), super::feedback::Step::Evaluate(expr)) = (listener, &step) {
            s.vm_issue_key(key, super::oracle::Event::ChildIssue(expr))?;
            if at != super::bytecode::Stamp::new(s) {
                Self::check_waiting(parents, blocks, s)?;
            }
        }
        Ok(step)
    }
    pub(in crate::runtime::vm) fn recheck_callers(&self, s: &Session) -> Result<(), EvalError> {
        Self::check_waiting(&self.frames, &self.program.blocks, s)
    }
    pub(in crate::runtime::vm) fn check_waiting(
        frames: &[Frame],
        blocks: &[super::bytecode::Block],
        s: &Session,
    ) -> Result<(), EvalError> {
        for frame in frames {
            if let Frame::NativeReturn(slot) = frame {
                slot.spec(s)?;
            }
            let application = match frame {
                Frame::Prepared(f) => f.apply.as_deref(),
                Frame::Reconstruct(f) => f.application.as_deref(),
                _ => None,
            };
            if let Some(app) = application {
                app.check(s)?;
            }
            if let Frame::Code(code) = frame {
                if code.pc != 0 {
                    use super::bytecode::Redirect;
                    match blocks[code.block].check_issue(s, code.last_pc)? {
                        // Already redirected cursors skipped the old range.
                        // Otherwise this is *during* operand one, not entry.
                        Some(Redirect::Map(_, end)) if code.pc < end => {
                            return Err(error("stale VM argument preparation for Function"));
                        }
                        Some(Redirect::Completion(i)) if i >= code.next_completion => {
                            let (_, _, source) = &blocks[code.block].completions[i];
                            let Expr::Call { head, .. } = &source.expr else {
                                return Err(error("invalid inline call source"));
                            };
                            return Err(error(&format!(
                                "stale VM argument preparation for {head}"
                            )));
                        }
                        _ => (),
                    }
                }
            }
        }
        Ok(())
    }

    /// Re-evaluate the conditions an in-place literal transition inherits
    /// from `enter_scope`. The stability verdict is the delivery check just
    /// made for the same atom; tracing, profiling and the memory limit can
    /// change while the machine is parked. Split from `&mut self` so a
    /// caller can keep the resident scope frame borrowed.
    fn literal_rearm_admitted(program: &mut Program, s: &Session) -> bool {
        program.tracing = s.vm_trace_passes();
        !program.tracing && program.profile.is_none() && s.current_memory_limit.is_none()
    }
}

pub(super) fn pop(values: &mut Vec<Expr>, base: usize) -> Result<Expr, EvalError> {
    if values.len() <= base {
        return Err(error("missing operand"));
    }
    values.pop().ok_or_else(|| error("missing operand"))
}

pub(super) fn take(
    values: &mut Vec<Expr>,
    base: usize,
    count: usize,
) -> Result<Vec<Expr>, EvalError> {
    let start =
        operand_start(values.len(), base, count).ok_or_else(|| error("missing operands"))?;
    Ok(values.split_off(start))
}

fn operand_start(len: usize, base: usize, count: usize) -> Option<usize> {
    len.checked_sub(count).filter(|start| *start >= base)
}
