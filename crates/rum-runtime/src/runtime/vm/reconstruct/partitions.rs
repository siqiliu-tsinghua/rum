//! One subset at a time. An Orderless head can have 2^N candidates; neither
//! a pause nor the match depth guard should require materializing that tree.
use super::attributed::Head;
use super::matching::{Test, visit_arg, visit_args};
use super::*;

#[derive(Clone, FrameRootTrace)]
pub(super) struct Partitions {
    head: Head,
    arg: MatcherArg,
    rest: Vec<MatcherArg>,
    parts: SharedArgs,
    indices: Vec<usize>,
    width: Option<usize>,
    end: usize,
    wrapped: bool,
    collecting: bool,
}

impl Partitions {
    pub(super) fn new(
        head: Head,
        arg: MatcherArg,
        rest: Vec<MatcherArg>,
        parts: SharedArgs,
        collecting: bool,
    ) -> Self {
        let n = parts.len();
        let available = || n.checked_sub(min_required_matcher_arg_count(&rest));
        let (min, max, longest) = match &arg {
            MatcherArg::Single(_) if head.flat.is_some() => (1, available(), false),
            MatcherArg::Single(_) => (1, Some(n.min(1)), false),
            MatcherArg::Sequence(spec) => (
                spec.min_len,
                available().map(|m| m.min(spec.max_len.unwrap_or(m))),
                spec.greediness == SequenceGreediness::Longest,
            ),
            MatcherArg::PatternSequenceGroup(group)
            | MatcherArg::OrderlessPatternSequenceGroup(group) => (
                min_required_matcher_arg_count(group),
                Some(n.min(max_possible_matcher_arg_count(group).unwrap_or(n))),
                false,
            ),
            MatcherArg::Optional(_) => (0, None, false),
        };
        let width = max
            .filter(|&m| m >= min)
            .map(|m| if longest { m } else { min });
        let end = if longest { min } else { max.unwrap_or(0) };
        let mut cursor = Self {
            head,
            arg,
            rest,
            parts,
            indices: Vec::new(),
            width,
            end,
            wrapped: false,
            collecting,
        };
        cursor.reset_indices();
        cursor
    }

    pub(super) fn selection(&self) -> (&MatcherArg, &[usize], bool) {
        (&self.arg, &self.indices, self.wrapped)
    }

    fn reverse(&self) -> bool {
        matches!(self.arg, MatcherArg::PatternSequenceGroup(_))
    }

    fn reset_indices(&mut self) {
        self.indices.clear();
        if let Some(width) = self.width {
            let start = if self.reverse() {
                self.parts.len() - width
            } else {
                0
            };
            self.indices.extend(start..start + width);
        }
    }

    fn next_subset(&mut self) -> bool {
        if !self.head.orderless {
            return false;
        }
        let n = self.parts.len();
        let k = self.indices.len();
        for i in (0..k).rev() {
            if self.reverse() {
                let min = if i == 0 { 0 } else { self.indices[i - 1] + 1 };
                if self.indices[i] > min {
                    self.indices[i] -= 1;
                    for j in i + 1..k {
                        self.indices[j] = n - k + j;
                    }
                    return true;
                }
            } else if self.indices[i] < n - k + i {
                self.indices[i] += 1;
                for j in i + 1..k {
                    self.indices[j] = self.indices[j - 1] + 1;
                }
                return true;
            }
        }
        false
    }

    fn next_pair(&mut self) -> Option<(SharedArgs, SharedArgs)> {
        let width = self.width?;
        let (mut selected, rest) = Session::vm_orderless_partition(&self.parts, &self.indices);
        if let (Some(head), [one], MatcherArg::Single(_)) =
            (&self.head.flat, selected.as_ref(), &self.arg)
        {
            if self.wrapped {
                selected = vec![Expr::call(head.clone(), vec![one.clone()])].into();
                self.wrapped = false;
            } else if !self.head.one_identity {
                self.wrapped = true;
                return Some((selected, rest));
            }
        }
        if !self.next_subset() {
            self.width = match width.cmp(&self.end) {
                std::cmp::Ordering::Less => Some(width + 1),
                std::cmp::Ordering::Greater => Some(width - 1),
                std::cmp::Ordering::Equal => None,
            };
            self.reset_indices();
        }
        Some((selected, rest))
    }

    pub(super) fn is_empty(&self) -> bool {
        // Retrying the last failed candidate also enters the depth guard.
        self.width.is_none() && !self.at_limit()
    }

    fn at_limit(&self) -> bool {
        self.head.orderless && self.head.depth >= Session::VM_ORDERLESS_LIMIT
    }

    pub(super) fn pop(&mut self) -> Option<Vec<Test>> {
        if self.at_limit() {
            self.head.depth = 0;
            self.width = None;
            return Some(vec![Test::MatchLimit]);
        }
        let (selected, rest) = self.next_pair()?;
        let mut candidate = self.head.clone();
        if candidate.orderless {
            candidate.depth += 1;
            // First-match retry enters a fresh match-depth guard. Collection
            // advances within the same choice level, even after a miss.
            if !self.collecting {
                self.head.depth = candidate.depth;
            }
        }
        let mut tests = candidate.selected(&self.arg, selected);
        tests.push(candidate.rest(self.rest.clone(), rest));
        Some(tests)
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        visit_arg(&self.arg, v);
        visit_args(&self.rest, v);
        v.visit_vm_capacity(self.indices.capacity(), size_of::<usize>());
    }
}

#[cfg(test)]
mod tests;
