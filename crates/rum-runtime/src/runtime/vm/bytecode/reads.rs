//! The emitter sees the session only through these queries. Callback and
//! definition blocks borrow the same recorder as their enclosing block.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{AttributeSet, BuiltinDispatch, EvalError, Session};
use rum_core::Symbol;

#[derive(Default, FrameRootTrace)]
struct Queries {
    attributes: Option<AttributeSet>,
    dispatch: Option<BuiltinDispatch>,
    feedback: Option<bool>,
    library: Option<bool>,
}

#[derive(Default, FrameRootTrace)]
pub(super) struct Decisions {
    generation: u64,
    heads: [Option<(Symbol, Queries)>; 4],
    fresh_only: bool,
}

impl Decisions {
    pub(super) fn reusable(&self) -> bool {
        !self.fresh_only
    }

    pub(super) fn matches(&self, s: &Session) -> bool {
        self.generation == s.engine.generation()
            && self
                .heads
                .iter()
                .map_while(Option::as_ref)
                .all(|(name, q)| {
                    q.attributes
                        .is_none_or(|a| s.attribute_set_for_symbol(name) == a)
                        && q.dispatch.is_none_or(|d| {
                            s.builtin_dispatch_spec_for_symbol(name)
                                .is_some_and(|spec| spec.dispatch == d)
                        })
                        && q.feedback
                            .is_none_or(|on| s.engine.feedback.is_some() == on)
                        && q.library.is_none_or(|on| s.engine.library.is_some() == on)
                })
    }
}

pub(super) struct Reads<'s> {
    pub(super) session: &'s Session,
    decisions: Option<&'s mut Decisions>,
}

impl<'s> Reads<'s> {
    pub(super) fn plain(session: &'s Session) -> Self {
        Self {
            session,
            decisions: None,
        }
    }

    pub(super) fn recording(session: &'s Session, decisions: &'s mut Decisions) -> Self {
        decisions.generation = session.engine.generation();
        Self {
            session,
            decisions: Some(decisions),
        }
    }

    fn head(&mut self, name: Symbol) -> Option<&mut Queries> {
        let d = self.decisions.as_deref_mut()?;
        if d.fresh_only {
            return None;
        }
        for slot in &mut d.heads {
            if slot.as_ref().is_none_or(|(s, _)| *s == name) {
                return Some(&mut slot.get_or_insert_with(|| (name, Queries::default())).1);
            }
        }
        d.fresh_only = true;
        None
    }

    pub(super) fn fresh_only(&mut self) {
        if let Some(d) = &mut self.decisions {
            d.fresh_only = true;
        }
    }

    /// Reads without a replayable decision (including negative admission
    /// checks) disqualify the whole emission before granting session access.
    pub(super) fn unclassified(&mut self) -> &Session {
        self.fresh_only();
        self.session
    }

    pub(super) fn attributes(&mut self, name: Symbol) -> AttributeSet {
        let attrs = self.session.attribute_set_for_symbol(&name);
        if let Some(q) = self.head(name) {
            q.attributes = Some(attrs);
        }
        attrs
    }

    pub(super) fn ordinary(&mut self, name: Symbol) -> bool {
        let Some(spec) = self.session.builtin_dispatch_spec_for_symbol(&name) else {
            self.fresh_only();
            return true;
        };
        if let Some(q) = self.head(name) {
            q.dispatch = Some(spec.dispatch);
        }
        spec.dispatch == BuiltinDispatch::Ordinary
    }

    pub(super) fn feedback(&mut self, name: Symbol) -> bool {
        let on = self.session.engine.feedback.is_some();
        if let Some(q) = self.head(name) {
            q.feedback = Some(on);
        }
        on
    }

    pub(super) fn library(&mut self, name: Symbol) -> bool {
        let on = self.session.engine.library.is_some();
        if let Some(q) = self.head(name) {
            q.library = Some(on);
        }
        on
    }

    #[inline(always)]
    pub(super) fn check_stack(&self) -> Result<(), EvalError> {
        if self.session.native_stack_budget_exhausted() {
            return Err(EvalError::StackLimitExceeded {
                limit: self.session.resource_limits.native_stack_limit,
            });
        }
        Ok(())
    }
}
