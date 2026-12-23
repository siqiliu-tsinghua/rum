//! Follow the actual rewrite stack. A pending Build plus its unvisited
//! siblings determines the position of each current match, including the
//! head and the value inside an association rule. No lookup by value.
use super::*;
use crate::runtime::vm::machine::{
    State,
    settled::{self, replacement},
};

impl Reconstruction {
    pub(in crate::runtime::vm) fn rewrite_origins(
        &self,
        state: &mut Option<Box<State>>,
        s: &Session,
        depth: usize,
        values: &[Expr],
    ) {
        use RuleApplicationSource as Source;
        if matches!(
            self.work.as_slice(),
            [
                Work::Collect(_),
                Work::Prepare(_) | Work::Eval(_),
                Work::Eval(_)
            ]
        ) {
            settled::visit(state, depth, 0, self.base);
        }
        let Some(r) = self.rewrite.as_deref() else {
            return;
        };
        if !matches!(
            r.source,
            Source::Replace
                | Source::ReplaceAll
                | Source::ReplaceRepeated
                | Source::ReplaceAllUnheld
        ) {
            return;
        }
        match self.work.as_slice() {
            [Work::Rewrite(Task::Rules(_)), Work::Eval(_), Work::Eval(_)] => {
                settled::visit(state, depth, 0, self.base);
            }
            [Work::Rewrite(Task::Rules(_)), Work::Eval(_)] => {
                settled::visit(state, depth, 1, self.base + 1);
            }
            [.., Work::Rewrite(Task::Rules(_))] => {
                if let Some(rules) = values.get(self.base + 1) {
                    replacement::rules(state, depth, self.base + 1, rules);
                }
                settled::save_result(state, depth, self.base);
                settled::discard(state, self.base);
            }
            [.., Work::Rewrite(Task::Options(..))] => settled::discard(state, self.base),
            [.., Work::Rewrite(Task::Again(..))] => settled::to_scan(state, depth, self.base),
            [.., Work::Rewrite(Task::Visit(_, 0))] if r.source == Source::ReplaceRepeated => {
                settled::restore_arguments(state, depth, self.base);
                settled::save_result(state, depth, self.base);
            }
            [.., Work::Rewrite(Task::Matched(_, _, i))] => {
                settled::discard(state, self.base);
                if values
                    .last()
                    .is_some_and(|v| is_system_symbol_name(v, "True"))
                {
                    let rule = &r.rules[*i];
                    let path = r.path(&self.work);
                    replacement::replace(
                        state,
                        depth,
                        self.base,
                        &path,
                        *i,
                        &rule.rhs,
                        &self.bindings,
                    );
                }
            }
            [
                ancestors @ ..,
                Work::Rewrite(Task::Build(Expr::Call { head, args }, mask)),
            ] => {
                if let Some(offsets) = r.splices(s, head, args, mask) {
                    replacement::splice(state, depth, &r.path(ancestors), &offsets);
                }
            }
            [Work::Eval(_)] | [Work::Rewrite(Task::Again(..)), Work::Eval(_)] => {
                settled::take_result(state, depth, self.base);
            }
            _ => (),
        }
    }
}

impl Rewrite {
    pub(in crate::runtime::vm::reconstruct) fn path(&self, work: &[Work]) -> Vec<usize> {
        let mut path = Vec::new();
        let mut remaining = 0;
        for item in work.iter().rev() {
            match item {
                Work::Rewrite(Task::Visit(..)) => remaining += 1,
                Work::Rewrite(Task::Build(Expr::Call { head, args }, mask)) => {
                    let child = mask
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, visit)| **visit)
                        .nth(remaining)
                        .map(|(index, _)| index);
                    if let Some(index) = child {
                        if self.source == RuleApplicationSource::Replace
                            && is_system_symbol_name(head, "Association")
                            && association_value(&args[index]).is_some()
                        {
                            path.push(1);
                        }
                        path.push(index);
                    } else {
                        path.push(replacement::HEAD_INDEX);
                    }
                    remaining = 0;
                }
                _ => (),
            }
        }
        path
    }

    fn splices(
        &self,
        s: &Session,
        head: &Expr,
        args: &[Expr],
        mask: &[bool],
    ) -> Option<Vec<(usize, bool)>> {
        let count = usize::from(self.heads) + mask.iter().filter(|visit| **visit).count();
        let mut children = self
            .completed
            .get(self.completed.len().checked_sub(count)?..)?
            .iter();
        let association = self.source == RuleApplicationSource::Replace
            && is_system_symbol_name(head, "Association");
        let head = if self.heads {
            &children.next()?.0
        } else {
            head
        };
        if s.attribute_set_for_head(head).sequence_hold()
            || !children
                .clone()
                .any(|(item, changed)| *changed && sequence_items(item).is_some())
        {
            return None;
        }
        let mut offsets = Vec::with_capacity(args.len());
        let mut start = 0;
        for (original, visit) in args.iter().zip(mask) {
            let splice = if *visit {
                let (value, changed) = children.next()?;
                if *changed && !(association && association_value(original).is_some()) {
                    sequence_items(value)
                } else {
                    None
                }
            } else {
                None
            };
            offsets.push((start, splice.is_some()));
            start += splice.map_or(1, <[Expr]>::len);
        }
        Some(offsets)
    }
}
