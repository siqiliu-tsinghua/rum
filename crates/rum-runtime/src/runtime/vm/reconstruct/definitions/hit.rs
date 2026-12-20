//! Reuse a current compiled subvalue hit, not a second matcher. The borrowed
//! rule lives only from admission to the ordinary Boolean continuation.
use super::*;
use crate::runtime::vm::{guest, resources::poll_guest};

pub(super) struct Subvalue<'s> {
    rule: &'s SubValue,
    identity: Rule,
    bindings: SymbolExprMap,
    turns: usize,
    peak: usize,
}

impl<'s> Subvalue<'s> {
    pub(super) fn new(
        s: &Session,
        reuse: Option<(&Program, &SymbolExprMap)>,
        rule: &'s SubValue,
        identity: Rule,
        bindings: SymbolExprMap,
    ) -> Option<Self> {
        // The ordinary matcher clears but retains a previous binding table.
        let (program, previous) = reuse?;
        if previous.capacity() != 0
            || !guest::unobserved(program, s)
            || rum_core::repr_profile_enabled()
        {
            return None;
        }
        #[cfg(test)]
        if crate::runtime::vm::machine::probe::observing_turns() {
            return None;
        }
        #[cfg(any(test, feature = "test-continuation-slots"))]
        if !s.engine.debug.observers.is_empty() {
            return None;
        }

        // fast_match_compiled succeeded on the same normalized target. It
        // checked arities and excluded Flat/Orderless/OneIdentity on the
        // matching symbol. The outer head is compound. Both matchers visit
        // head first, then args left to right, binding after each inner test.
        let MatcherNode::Call { head, args } = &rule.matcher else {
            return None;
        };
        let MatcherNode::Call { head, args: inner } = head.as_ref() else {
            return None;
        };
        if !matches!(
            head.as_ref(),
            MatcherNode::Exact(Expr::Atom(Atom::Symbol(_)))
        ) {
            return None;
        }
        // At most one Vec growth. After both Calls expand, Matched, Boolean,
        // both argument lists and the symbol are pending. A Named leaf adds
        // one temporary Bind only after the symbol has been consumed.
        let peak = 3 + inner.len() + args.len();
        if peak > 2 * Reconstruction::INITIAL_WORK_CAPACITY {
            return None;
        }
        let mut turns = peak; // two Calls, symbol and leaves
        for arg in inner.iter().chain(args) {
            let MatcherArg::Single(node) = arg else {
                return None;
            };
            let leaf = if let MatcherNode::Named { inner, .. } = node {
                turns += 2; // Named and Bind
                inner.as_ref()
            } else {
                node
            };
            if !matches!(leaf, MatcherNode::Exact(_) | MatcherNode::Blank { .. }) {
                return None;
            }
        }
        Some(Self {
            rule,
            identity,
            bindings,
            turns,
            peak,
        })
    }

    pub(super) fn deliver(
        self,
        s: &Session,
        cursor: &mut Reconstruction,
        scan: Box<Scan>,
    ) -> Result<Step, EvalError> {
        // The omitted Match tests cannot issue a guest call or change depth.
        // Keep each cancellation point and the capacity visible to the RHS.
        for _ in 0..self.turns {
            poll_guest(s)?;
        }
        cursor.work.reserve(self.peak);
        cursor.bindings = self.bindings;
        cursor.matched = true;
        cursor.work.push(Work::Matched(Box::new(Matched {
            scan,
            lhs: self.rule.lhs.clone(),
            rhs: self.rule.rhs.clone(),
            splice: self.rule.rhs_may_splice_without_bindings,
            source: Some(RuleApplicationSource::SubValue),
            identity: self.identity,
        })));
        cursor.work.push(Work::Boolean);
        Ok(Step::Continue)
    }
}
