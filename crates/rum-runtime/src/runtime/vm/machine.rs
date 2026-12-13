//! The host input boundary owns one machine. Normal returns, calls and
//! traversal callbacks run in a loop over the machine's two stacks.
use std::sync::Mutex;

use super::boundary::{Boundary, BoundaryFrame};
use super::bytecode::Program;
use super::error;
use super::frames::{Code, Frame};
use super::resources::{ParkedMachine, poll_interrupt};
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
    machine.drive_segment(session, None, native_resume)
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Machine {
    pub(in crate::runtime) program: Program,
    pub(in crate::runtime) frames: Vec<Frame>,
    pub(in crate::runtime) values: Vec<Expr>,
    /// Active symbol evaluations retain their entry epoch through host pauses.
    pub(super) active_evaluations: super::cycles::Active,
    /// Immediate own values verified symbol-free, with the generation and the
    /// attribute revision that made the verdict valid.
    pub(super) closed_own_values: Vec<(Symbol, u64, u64)>,
    pub(super) parked_profile: Option<Box<super::profile::Parked>>,
}

impl Machine {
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
        Ok(Self {
            program,
            frames: vec![Frame::Code(root)],
            values: Vec::new(),
            active_evaluations: Default::default(),
            closed_own_values: Vec::new(),
            parked_profile: None,
        })
    }

    pub(super) fn drive(self, session: &mut Session) -> Result<Expr, EvalError> {
        self.drive_after_wake(session, None)
    }

    pub(super) fn drive_after_wake(
        self,
        session: &mut Session,
        wake_error: Option<EvalError>,
    ) -> Result<Expr, EvalError> {
        self.drive_segment(session, wake_error, false)
    }

    fn drive_segment(
        mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
        native_resume: bool,
    ) -> Result<Expr, EvalError> {
        let parent = session.engine.enter_segment(native_resume);
        // An explicit resume from a callback runs the already published
        // owner, not a low-level child of the borrowing native handler.
        let caller = session.engine.take_native();
        let active = session.engine.active_bytes();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_after_wake(session, wake_error)
        }));
        session.engine.leave_segment(parent);
        if let Some(caller) = caller {
            session.engine.lend_native(caller)?;
        }
        let outcome = match outcome {
            Ok(result) => result,
            Err(payload) => {
                self.restore_panicked_trials(session);
                session.set_vm_active_bytes(active);
                std::panic::resume_unwind(payload)
            }
        };
        if matches!(outcome, Err(crate::suspended_request_error!(EvalError))) {
            let input = matches!(outcome, Err(EvalError::InputRequired { .. }));
            session.engine.parked(input);
            if !input {
                session.begin_vm_pause();
            }
            #[cfg(any(test, feature = "test-continuation-slots"))]
            let listeners = if input {
                self.input_listeners(session, 0)
            } else {
                Vec::new()
            };
            let guards = self
                .frames
                .iter()
                .rev()
                .filter_map(|frame| match frame {
                    Frame::Scope(f) => f.phase.retirement(),
                    _ => None,
                })
                .collect::<Vec<_>>();
            // A nested cleanup can itself wait for input. The retirement driver
            // compares the leaf depth with its caller before requeueing it.
            for frame in self.frames.iter().rev() {
                if let Frame::Scope(scope) = frame {
                    #[cfg(any(test, feature = "test-continuation-slots"))]
                    if input {
                        if let super::scope::Phase::Monitor(m) = &scope.phase {
                            m.count_parked_option();
                        }
                    }
                    if let super::scope::Phase::File(cursor) = &scope.phase {
                        cursor.leave_segment(session);
                    }
                }
            }
            #[cfg(test)]
            let guards = input
                .then(|| self.direct_input_listener(session))
                .flatten()
                .map(super::scope::Retirement::Observed)
                .into_iter()
                .chain(guards);
            let caller = session.evaluation_depth;
            let leaf_depth = caller.get().saturating_add(self.frames.len());
            let boundary = Boundary::Machine {
                machine: Mutex::new(Some(ParkedMachine(self))),
                input,
                caller_depth: caller.get(),
            };
            let scopes = guards
                .into_iter()
                .map(|guard| (caller.get(), Boundary::Scope(guard)));
            for (depth, payload) in std::iter::once((leaf_depth, boundary)).chain(scopes) {
                session.evaluation_depth.restore(depth);
                crate::resume_or_suspend!(insert session, BoundaryFrame { payload });
            }
            session.evaluation_depth = caller;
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
        if parent == super::pause::Segment::Idle && !native_resume {
            session.engine.resume_step(false);
        }
        outcome
    }

    #[cfg(test)]
    pub(in crate::runtime) fn run_until_input(
        &mut self,
        session: &mut Session,
    ) -> Result<Expr, EvalError> {
        self.run_after_wake(session, None)
    }

    fn run_after_wake(
        &mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
    ) -> Result<Expr, EvalError> {
        let mut profile = super::profile::Active::resume(self.parked_profile.take());
        if let Some(error) = wake_error {
            self.raise(session, error, &mut profile)?;
        }
        let result = self.run_segment(session, &mut profile, session.engine.active_bytes());
        if matches!(result, Err(crate::suspended_request_error!(EvalError))) {
            self.materialize_guarded_scalar();
            self.park_profile(
                &mut profile,
                matches!(result, Err(EvalError::InputRequired { .. })),
            );
        }
        result
    }

    fn run_segment(
        &mut self,
        session: &mut Session,
        profile: &mut super::profile::Active,
        active: usize,
    ) -> Result<Expr, EvalError> {
        let mut result = self.run(session, active, profile);
        while let Err(err) = result {
            if let EvalError::InputRequired { request } = &err {
                match self.retire_child(session, request, profile) {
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
