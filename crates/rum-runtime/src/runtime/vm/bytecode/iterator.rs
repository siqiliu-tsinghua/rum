use super::reads::{Decisions, Reads};
use super::{super::frames::Code, Program};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::native_stack_guard::native_stack_headroom;
use crate::runtime::{EvalError, Session};
use rum_core::Expr;

type Watermark = (usize, usize);

/// The iterator owns the interval [before, after) in its machine's Program.
/// A running turn owns everything emitted above `after`.
#[derive(FrameRootTrace)]
pub(in crate::runtime) struct BodyBlock {
    block: usize,
    before: Watermark,
    after: Watermark,
    headroom: usize,
    decisions: Decisions,
}

impl BodyBlock {
    pub(in crate::runtime::vm) fn release(self: Box<Self>, program: &mut Program) {
        program.truncate_to(self.before);
    }
}

impl Program {
    /// All temporary entries emit through this boundary. Only an eligible
    /// iterator advances the release checkpoint past the code just emitted.
    pub(in crate::runtime::vm) fn temporary_code(
        &mut self,
        s: &Session,
        expr: Expr,
        base: usize,
        top: bool,
        retain: Option<(&mut Option<Box<BodyBlock>>, usize)>,
    ) -> Result<Code, EvalError> {
        let before = self.watermark();
        let mut checkpoint = before;
        let block = if let Some((owner, headroom)) = retain {
            let mut decisions = Decisions::default();
            let block = self.block(
                &mut Reads::recording(s, &mut decisions),
                &expr,
                &[],
                top,
                false,
            )?;
            if decisions.reusable() {
                checkpoint = self.watermark();
                *owner = Some(Box::new(BodyBlock {
                    block,
                    before,
                    after: checkpoint,
                    headroom,
                    decisions,
                }));
            }
            block
        } else {
            self.block(&mut Reads::plain(s), &expr, &[], top, false)?
        };
        self.temporaries.push((block, checkpoint.0, checkpoint.1));
        Ok(Code::new(
            block,
            base,
            Vec::new(),
            self.tracing.then_some(expr),
        ))
    }

    // Sample both entries at this frame, including when resuming on a new thread.
    #[inline(never)]
    pub(in crate::runtime::vm) fn iterator_code(
        &mut self,
        s: &Session,
        expr: Expr,
        base: usize,
        #[cfg(test)] name: Option<rum_core::Symbol>,
        owner: &mut Option<Box<BodyBlock>>,
    ) -> Result<Code, EvalError> {
        let headroom = if self.tracing || self.profile.is_some() || s.current_memory_limit.is_some()
        {
            None
        } else {
            native_stack_headroom(s.resource_limits.native_stack_limit)
        };
        if let Some(body) = owner.as_ref() {
            if headroom.is_some_and(|bytes| bytes >= body.headroom) && body.decisions.matches(s) {
                self.temporaries
                    .push((body.block, body.after.0, body.after.1));
                return Ok(Code::new(body.block, base, Vec::new(), None));
            }
        }
        let retain = owner.is_none().then_some(headroom).flatten();
        if let Some(stale) = owner.take() {
            stale.release(self);
        }
        #[cfg(test)]
        let watch = name.and_then(|name| s.vm_event_key(name).map(|_| (name, expr.clone())));
        let code = self.temporary_code(s, expr, base, false, retain.map(|bytes| (owner, bytes)))?;
        #[cfg(test)]
        if let Some((name, expr)) = watch {
            self.blocks[code.block].body_listener = s.vm_body_compiled(name, &expr);
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::native_stack_guard::NativeStackEntry;

    // Switch modes with an interval already owned, as can happen between turns.
    // Installing the actual profile plan exercises code emission and truncation
    // without enabling the process profiler or depending on its environment.
    #[test]
    fn iterator_entry_uses_fresh_temporaries_in_observed_modes() {
        let _entry = NativeStackEntry::enter();
        for mode in ["tracing", "profile", "limit"] {
            let mut s = Session::new_suspension_vm();
            let expr = s.lower_text("f[0]").unwrap();
            let mut program = Program::default();
            let mut owner = None;
            for turn in 0..3 {
                if turn == 1 {
                    match mode {
                        "tracing" => program.tracing = true,
                        "profile" => program.profile = Some(Box::default()),
                        _ => s.current_memory_limit = Some(usize::MAX),
                    }
                }
                let code = program
                    .iterator_code(&s, expr.clone(), 0, None, &mut owner)
                    .unwrap();
                if turn == 0 {
                    assert!(owner.is_some());
                } else {
                    assert!(
                        owner.is_none(),
                        "{mode} retained iterator bytecode on turn {turn}"
                    );
                    assert_eq!(code.trace_source.is_some(), mode == "tracing");
                    if let Some(plan) = &program.profile {
                        assert!(plan.has_ranges(code.block));
                    }
                }
                program.release_block(code.block);
                assert_eq!(program.watermark(), (usize::from(turn == 0), 0));
                if let Some(plan) = &program.profile {
                    assert!(!plan.has_ranges(code.block));
                }
            }
        }
    }

    #[test]
    fn iterator_turn_releases_rhs_code_and_preserves_the_compiled_body() {
        let _entry = NativeStackEntry::enter();
        let s = Session::new_suspension_vm();
        let mut p = Program::compile(&s, &Expr::small_integer(0)).unwrap();
        let lhs = s.lower_text("f[0]").unwrap();
        p.definition(&s, &lhs, &Expr::small_integer(1), None)
            .unwrap();
        let before = p.watermark();
        let mut owner = None;
        let code = p
            .iterator_code(&s, lhs.clone(), 0, None, &mut owner)
            .unwrap();
        let after = p.watermark();
        p.definition(&s, &lhs, &Expr::small_integer(9), None)
            .unwrap();
        let child = p
            .temporary_code(&s, Expr::small_integer(5), 0, false, None)
            .unwrap();
        let top = p.watermark();
        let capacities = (p.blocks.capacity(), p.definitions.capacity());
        p.release_block(code.block);
        assert_eq!(p.watermark(), top, "only the top temporary may release");
        p.release_block(child.block);
        p.release_block(code.block);
        assert_eq!(
            p.watermark(),
            after,
            "turn preserves body and discards RHS definition"
        );
        owner.unwrap().release(&mut p);
        assert_eq!(p.watermark(), before, "owner restores both Program lengths");
        assert_eq!((p.blocks.capacity(), p.definitions.capacity()), capacities);
        assert!(p.temporaries.is_empty());
    }
}
