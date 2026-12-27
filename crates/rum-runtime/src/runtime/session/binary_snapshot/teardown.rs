//! A failed import can own a partial matcher, installed matchers and
//! partially assembled calls at the same time. Keep the top 16 levels
//! bounded by the native headroom check. Below that, retain call handles
//! in construction order and consume matcher children with an explicit
//! stack. Neither cleanup path needs to allocate after an error.

use super::{Budget, Expr, Result, Session, matcher::blank};
use crate::runtime::{MatcherArg, MatcherNode};
use std::cell::{Cell, RefCell};
use std::vec::IntoIter;

const SHALLOW: usize = 16;

enum Work {
    Node(MatcherNode),
    Pairs(IntoIter<(MatcherNode, MatcherNode, bool)>),
    Alternatives(IntoIter<MatcherNode>),
    Args(IntoIter<MatcherArg>),
}

#[derive(Default)]
pub(super) struct Cleanup {
    depth: Cell<usize>,
    calls: RefCell<Vec<Expr>>,
    work: RefCell<Vec<Work>>,
}

impl Cleanup {
    #[inline]
    pub(super) fn note_depth(&self, depth: usize) {
        self.depth.set(self.depth.get().max(depth));
    }

    // A call clone only increments the two Arc counters. No atom payload
    // is cloned, even if the head or an argument is a large string.
    pub(super) fn keep<const VERSION: u16>(
        &self,
        value: &Expr,
        depth: usize,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        if depth > SHALLOW && matches!(value, Expr::Call { .. }) {
            budget.push(&mut self.calls.borrow_mut(), value.clone())?;
        }
        Ok(())
    }

    pub(super) fn prepare<const VERSION: u16>(&self, budget: &Budget<VERSION>) -> Result<()> {
        let depth = self.depth.get();
        let mut pending = self.work.borrow_mut();
        if depth > SHALLOW && pending.capacity() == 0 {
            // At most two deferred siblings per input level (a key/value
            // pair and its tail). Allow also for the synthetic OptionsPattern
            // rule alternatives and an outer DefinitionCondition.
            *pending = budget.vec(2 * depth + 8)?;
        }
        Ok(())
    }

    #[inline]
    pub(super) fn stage(&self, stage: &mut Session) {
        if self.work.borrow().capacity() == 0 {
            return;
        }
        for (owner, def) in &mut stage.definitions {
            let installed = stage
                .installed_system_down_values
                .get(owner)
                .map_or(0, Vec::len);
            for entry in def.down_values.iter_mut().skip(installed) {
                self.matcher(&mut entry.matcher);
            }
            for entry in &mut def.up_values {
                self.matcher(&mut entry.matcher);
            }
            for entry in &mut def.sub_values {
                self.matcher(&mut entry.matcher);
            }
        }
    }

    #[inline]
    pub(super) fn matcher(&self, root: &mut MatcherNode) {
        use MatcherNode::*;
        let mut pending = self.work.borrow_mut();
        if pending.capacity() == 0 {
            return;
        }
        pending.push(Work::Node(std::mem::replace(root, blank())));
        while let Some(item) = pending.pop() {
            #[cfg(test)]
            RETIRED.set(RETIRED.get() + 1);
            match item {
                Work::Node(node) => match node {
                    Exact(_) | Blank { .. } => (),
                    Named { inner, .. } | Condition { inner, .. } | PatternTest { inner, .. } => {
                        pending.push(Work::Node(*inner));
                    }
                    DefinitionCondition(rule) => pending.push(Work::Node(rule.inner)),
                    Except { excluded, inner } => {
                        pending.push(Work::Node(*excluded));
                        pending.push(Work::Node(*inner));
                    }
                    KeyValuePattern(pairs) => pending.push(Work::Pairs(pairs.into_iter())),
                    Alternatives(items) => pending.push(Work::Alternatives(items.into_iter())),
                    Call { head, args } => {
                        pending.push(Work::Args(args.into_iter()));
                        pending.push(Work::Node(*head));
                    }
                },
                Work::Pairs(mut items) => {
                    if let Some((k, v, _)) = items.next() {
                        pending.push(Work::Pairs(items));
                        pending.push(Work::Node(v));
                        pending.push(Work::Node(k));
                    }
                }
                Work::Alternatives(mut items) => {
                    if let Some(item) = items.next() {
                        pending.push(Work::Alternatives(items));
                        pending.push(Work::Node(item));
                    }
                }
                Work::Args(mut args) => {
                    if let Some(mut arg) = args.next() {
                        pending.push(Work::Args(args));
                        loop {
                            pending.push(match arg {
                                MatcherArg::Single(node) => Work::Node(node),
                                MatcherArg::Sequence(seq) => Work::Node(seq.matcher),
                                MatcherArg::Optional(optional) => {
                                    arg = *optional.inner;
                                    continue;
                                }
                                MatcherArg::PatternSequenceGroup(xs)
                                | MatcherArg::OrderlessPatternSequenceGroup(xs) => {
                                    Work::Args(xs.into_iter())
                                }
                            });
                            break;
                        }
                    }
                }
            }
        }
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        // Parents were built last. When their last handle goes away, every
        // deep child still has a live handle, including on a partial build.
        while self.calls.get_mut().pop().is_some() {
            #[cfg(test)]
            RELEASED.set(RELEASED.get() + 1);
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static RETIRED: Cell<usize> = const { Cell::new(0) };
    pub(super) static RELEASED: Cell<usize> = const { Cell::new(0) };
}
