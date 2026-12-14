//! A suspended instruction carries the return points of its enclosing
//! evaluations. One linear block can contain several such levels. Only the
//! cycle-tracked subset occupies space on the session's evaluation stack.
use super::super::control::Held;
use super::{EvalError, Frame, Machine, Session};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvaluationStackEntry, model::EvaluationDepth, should_track_evaluation_cycle};
use rum_core::Expr;

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Return {
    frame: usize,
    end: Option<usize>,
    stack: usize,
    depth: usize,
}

impl Return {
    /// The caller's stack length this level restores when its pass at `pc`
    /// closes it: a source level at its exclusive end, or a frame's own root
    /// at the block's end. `None` when this level does not close here.
    pub(super) fn closing_prefix(&self, frame: usize, pc: usize, root: bool) -> Option<usize> {
        (self.frame == frame && (self.end == Some(pc) || (self.end.is_none() && root)))
            .then_some(self.stack)
    }
}

pub(super) struct Prefix {
    stack: usize,
    depth: EvaluationDepth,
    levels: usize,
}

impl Machine {
    pub(in crate::runtime::vm) fn outer_depth(&self, s: &Session) -> usize {
        self.state
            .as_ref()
            .and_then(|st| st.returns.first())
            .map_or(s.evaluation_depth.get(), |m| m.depth)
    }

    pub(in crate::runtime::vm) fn outer_prefix(&self) -> usize {
        self.state
            .as_ref()
            .and_then(|st| st.returns.first())
            .map_or(usize::MAX, |m| m.stack)
    }

    /// Stack length at the first evaluation nested inside this scope.
    /// Untracked levels still increase depth but have no cycle root.
    pub(in crate::runtime::vm) fn projected_prefix(&self, frame: usize) -> Option<usize> {
        let marks = &self.state.as_ref()?.returns;
        marks
            .get(marks.partition_point(|m| m.frame < frame))
            .map(|m| m.stack)
    }

    pub(in crate::runtime::vm) fn projected_depth(&self, end: usize) -> Option<usize> {
        self.state
            .as_ref()?
            .returns
            .iter()
            .rev()
            .find(|m| m.frame < end)
            .map(|m| m.depth + 1)
    }

    /// Publish live caller roots before crossing the native ABI. Preserve a
    /// prefix restored by a previous wait, including its original epochs.
    pub(super) fn project_levels(&mut self, s: &mut Session) -> Prefix {
        let marks = &mut self.state.get_or_insert_default().returns;
        let saved = Prefix {
            stack: s.evaluation_stack.len(),
            depth: s.evaluation_depth,
            levels: marks.len(),
        };
        let mut seen = 0;
        for (frame, f) in self.frames.iter().enumerate() {
            let Frame::Code(code) = f else { continue };
            let block = &self.program.blocks[code.block];
            let mut enter = |source: &Expr, end| {
                seen += 1;
                if seen <= saved.levels {
                    return;
                }
                let depth = s.evaluation_depth.get();
                marks.push(Return {
                    frame,
                    end,
                    stack: s.evaluation_stack.len(),
                    depth,
                });
                let expr = Held::instantiate_source(source, &block.parameters, &code.locals);
                if should_track_evaluation_cycle(&expr) {
                    let entry = EvaluationStackEntry {
                        expr,
                        epoch: s.evaluation_epoch,
                    };
                    if s.current_memory_limit.is_some() {
                        s.push_accounted_evaluation_entry(entry);
                    } else {
                        s.evaluation_stack.push(entry);
                    }
                }
                s.evaluation_depth.enter_level(depth);
            };
            if let Some(root) = &block.root {
                enter(root, None);
            }
            for (start, end, source) in block.sources.iter().rev() {
                if *start <= code.last_pc && code.last_pc < *end {
                    enter(source, Some(*end));
                }
            }
        }
        saved
    }
    pub(super) fn restore_prefix(&mut self, s: &mut Session, saved: Prefix, waiting: bool) {
        s.truncate_accounted_evaluation_stack(saved.stack);
        s.evaluation_depth = saved.depth;
        if !waiting {
            if let Some(state) = &mut self.state {
                state.returns.truncate(saved.levels);
            }
        }
    }

    pub(super) fn with_input(
        &mut self,
        s: &mut Session,
        issue: impl FnOnce(&mut Session) -> Result<Expr, EvalError>,
    ) -> Result<Expr, EvalError> {
        let prefix = self.project_levels(s);
        let result = issue(s);
        self.restore_prefix(
            s,
            prefix,
            matches!(result, Err(EvalError::InputRequired { .. })),
        );
        result
    }

    /// A child must deliver its result *before* the containing instruction
    /// range can end. Advancing the caller PC alone does not complete a call.
    pub(super) fn finish_levels(&mut self, s: &mut Session) -> Result<(), EvalError> {
        let Some(st) = &mut self.state else {
            return Ok(());
        };
        while let Some(mark) = st.returns.last() {
            if mark.frame < self.frames.len()
                && !(mark.frame + 1 == self.frames.len()
                    && matches!(self.frames.last(),
                   Some(Frame::Code(c)) if mark.end.is_some_and(|end| c.pc >= end)))
            {
                break;
            }
            s.truncate_accounted_evaluation_stack(mark.stack);
            s.evaluation_depth.restore(mark.depth);
            st.returns.pop();
            #[cfg(test)]
            s.record_context_for_test("return");
            if let Some(value) = self.values.last() {
                s.enforce_active_resource_limits_for_expr(value)?;
            }
        }
        Ok(())
    }

    pub(in crate::runtime::vm) fn discard_levels(&mut self, floor: usize) {
        if let Some(st) = &mut self.state {
            let keep = st.returns.partition_point(|m| m.frame < floor);
            st.returns.truncate(keep);
        }
    }

    pub(in crate::runtime::vm) fn unwind_levels(&mut self, s: &mut Session, floor: usize) {
        if let Some(st) = &mut self.state {
            while let Some(mark) = st.returns.last().filter(|m| m.frame >= floor) {
                s.truncate_accounted_evaluation_stack(mark.stack);
                s.evaluation_depth.restore(mark.depth);
                st.returns.pop();
            }
        }
    }
}
