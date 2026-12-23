//! Observe the tests the matcher actually schedules, including retries.
//! Never run a matcher, a second predicate, or a lookup by value to infer
//! which binding was chosen.
use super::{arguments::Argument, matching::Test, *};
use crate::runtime::vm::machine::{
    State,
    settled::{self, pattern},
};

pub(in crate::runtime::vm) struct Schedule {
    at: usize,
    plan: Plan,
}

enum Plan {
    Candidate,
    End,
    Same,
    Identity,
    Call,
    Ordered(usize),
    Suffix(usize),
    Split(usize, Pick, Indices),
}

#[derive(Clone, Copy)]
enum Pick {
    Item(bool),
    Sequence,
    Group,
}

enum Indices {
    First(usize),
    Subset(Vec<usize>),
}

impl Reconstruction {
    pub(in crate::runtime::vm) fn match_turn(
        &self,
        s: &Session,
        state: &mut Option<Box<State>>,
        depth: usize,
        slot: usize,
    ) -> Option<Schedule> {
        let at = self.work.len().checked_sub(1)?;
        let schedule = |plan| Some(Schedule { at, plan });
        let test = match self.work.last()? {
            Work::Scan(_) | Work::Rewrite(rewrite::Task::Scan(..) | rewrite::Task::Visit(..)) => {
                return schedule(Plan::Candidate);
            }
            Work::Eval(_) | Work::EvalGuard(_) => {
                pattern::evaluate(state, depth, slot);
                return None;
            }
            Work::Collect(c) => {
                if let collect::Collect::Configure(_, _) = c.as_ref() {
                    settled::collection::start(state, depth, self.base);
                }
                return None;
            }
            Work::Match(t) => t,
            _ => return None,
        };
        let plan = match test {
            Test::Argument(arg) => return schedule(self.argument_plan(arg)),
            Test::Answer(base) => {
                settled::discard(state, *base);
                Plan::End
            }
            _ if !self.matched => Plan::End,
            Test::Bind(name, _) => {
                pattern::bind(state, depth, at, *name, !self.bindings.contains_key(name));
                return None;
            }
            Test::Guard(expr) | Test::ScopedGuard(expr, _) => {
                pattern::guard(state, depth, slot, expr, &self.bindings);
                return None;
            }
            Test::Predicate(..) => {
                pattern::predicate(state, depth, at);
                return None;
            }
            Test::Node(MatcherNode::Call { head, .. }, value) => {
                if matcher_head_has_attribute(head, s, Attribute::OneIdentity)
                    && matches!(head.as_ref(),MatcherNode::Exact(h) if !matches!(value,Expr::Call{head,..} if head.as_ref()==h))
                {
                    Plan::Identity
                } else {
                    Plan::Call
                }
            }
            Test::Node(..) | Test::Item(..) => Plan::Same,
            _ => Plan::End,
        };
        schedule(plan)
    }

    fn argument_plan(&self, arg: &Argument) -> Plan {
        use Argument::*;
        match arg {
            Retry(choices, _) if !self.matched => match choices {
                Branches::Ready(_) => Plan::Same,
                Branches::Lengths(plan) => Plan::Split(
                    0,
                    Pick::Sequence,
                    Indices::Subset((0..plan.next.unwrap_or(0)).collect()),
                ),
                Branches::Partitions(p) => {
                    let (arg, indices, wrapped) = p.selection();
                    Plan::Split(0, pick(arg, wrapped), Indices::Subset(indices.to_vec()))
                }
            },
            Except(..) => Plan::Same,
            _ if !self.matched => Plan::End,
            Ordered(args, parts, start) => match args.front() {
                Some(MatcherArg::Single(_)) => Plan::Ordered(*start),
                Some(MatcherArg::Optional(_)) => Plan::Suffix(*start),
                Some(MatcherArg::Sequence(_)) => Plan::Split(
                    *start,
                    Pick::Sequence,
                    Indices::First(parts.len().saturating_sub(*start)),
                ),
                _ => Plan::Same,
            },
            Attributed(head, args, parts) => {
                let Some(arg) = args.first() else {
                    return Plan::End;
                };
                if matches!(arg, MatcherArg::Optional(_))
                    || !head.orderless
                        && matches!(
                            arg,
                            MatcherArg::PatternSequenceGroup(_)
                                | MatcherArg::OrderlessPatternSequenceGroup(_)
                        )
                {
                    Plan::Same
                } else {
                    let n = parts.len();
                    let chosen = if matches!(arg, MatcherArg::PatternSequenceGroup(_)) {
                        let cursor = partitions::Partitions::new(
                            head.clone(),
                            arg.clone(),
                            args[1..].to_vec(),
                            parts.clone(),
                            false,
                        );
                        Indices::Subset(cursor.selection().1.to_vec())
                    } else {
                        Indices::First(n)
                    };
                    Plan::Split(0, pick(arg, false), chosen)
                }
            }
            _ => Plan::End,
        }
    }

    pub(in crate::runtime::vm) fn matched_turn(
        &self,
        state: &mut Option<Box<State>>,
        depth: usize,
        schedule: Schedule,
    ) {
        let Schedule { at, plan } = schedule;
        if matches!(plan, Plan::Candidate) {
            match self.work.as_slice() {
                [.., Work::Matched(_), Work::Boolean, Work::Match(_)] => {
                    pattern::begin(state, depth, self.work.len() - 1, None);
                }
                [
                    ..,
                    Work::Rewrite(rewrite::Task::Matched(..)),
                    Work::Boolean,
                    Work::Match(_),
                ] => {
                    if let Some(r) = &self.rewrite {
                        pattern::begin(
                            state,
                            depth,
                            self.work.len() - 1,
                            Some(&r.path(&self.work)),
                        );
                    }
                }
                _ => {
                    if let Some(lhs) = self.compact_pattern() {
                        pattern::compact(state, depth, lhs);
                    }
                }
            }
            return;
        }
        let work = self.work.get(at..).unwrap_or_default();
        pattern::schedule(state, depth, at, |child, send| {
            let mut low = at;
            let mut actions = work;
            let relative = match &plan {
                Plan::Split(start, ..) | Plan::Suffix(start) => {
                    child.and_then(|i| i.checked_sub(*start))
                }
                _ => child,
            };
            if matches!(actions.first(),Some(Work::Match(Test::Argument(arg))) if matches!(arg.as_ref(),Argument::Retry(..)))
            {
                send(low, true, relative);
                low += 1;
                actions = &actions[1..];
            }
            let Some((last, rest)) = actions.split_last() else {
                return;
            };
            match &plan {
                Plan::Call => {
                    let Some(i) = child else { return };
                    if i == usize::MAX {
                        send(low + rest.len(), true, None);
                    } else if matches!(rest, [Work::Match(Test::Argument(_))]) {
                        send(low, false, None);
                    } else if let Some(target) = rest.len().checked_sub(i + 1) {
                        send(low + target, true, None);
                    }
                }
                Plan::Ordered(start) if matches!(last, Work::Match(Test::Node(..))) => {
                    if child == Some(*start) {
                        send(low + rest.len(), true, None);
                    } else if !rest.is_empty() {
                        send(low, false, None);
                    }
                }
                Plan::Identity => {
                    if matches!(rest, [Work::Match(Test::Argument(_))]) {
                        send(low, false, Some(0));
                    } else if matches!(rest, [Work::Match(Test::Node(..))]) {
                        send(low, false, None);
                    }
                }
                Plan::Same | Plan::Suffix(_) => {
                    for (offset, action) in actions.iter().enumerate() {
                        if receives(action) {
                            send(low + offset, true, relative);
                        }
                    }
                }
                Plan::Split(_, pick, indices) => {
                    let Some(input) = relative else { return };
                    let Some((Work::Match(Test::Argument(next)), tests)) = actions.split_first()
                    else {
                        return;
                    };
                    let remaining = match next.as_ref() {
                        Argument::Ordered(_, parts, _) | Argument::Attributed(_, _, parts) => {
                            parts.len()
                        }
                        _ => return,
                    };
                    let (width, chosen) = match indices {
                        Indices::First(total) => {
                            let width = total.saturating_sub(remaining);
                            (width, if input < width { Ok(input) } else { Err(width) })
                        }
                        Indices::Subset(items) => (items.len(), items.binary_search(&input)),
                    };
                    let index = match chosen {
                        Ok(index) => index,
                        Err(before) => {
                            send(low, true, input.checked_sub(before));
                            return;
                        }
                    };
                    for (position, action) in tests.iter().rev().enumerate() {
                        if !receives(action) {
                            continue;
                        }
                        let target = low + tests.len() - position;
                        match pick {
                            Pick::Sequence if position < width => {
                                if position == index {
                                    send(target, true, None);
                                }
                            }
                            Pick::Item(false) if width == 1 => send(target, true, None),
                            _ => send(target, true, Some(index)),
                        }
                    }
                }
                _ => (),
            }
        });
    }
}

fn pick(arg: &MatcherArg, wrapped: bool) -> Pick {
    match arg {
        MatcherArg::Single(_) => Pick::Item(wrapped),
        MatcherArg::Sequence(_) => Pick::Sequence,
        _ => Pick::Group,
    }
}

fn receives(work: &Work) -> bool {
    match work {
        Work::Match(Test::Argument(arg)) => matches!(
            arg.as_ref(),
            Argument::Ordered(..) | Argument::Attributed(..) | Argument::Except(..)
        ),
        Work::Match(Test::Node(..) | Test::Item(..) | Test::Bind(..) | Test::Predicate(..)) => true,
        _ => false,
    }
}
