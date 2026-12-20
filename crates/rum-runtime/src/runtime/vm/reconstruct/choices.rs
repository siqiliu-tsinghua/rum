//! Resume one candidate at a time. In particular, a sequence with N possible
//! lengths retains one input vector across a suspended predicate.
use super::arguments::{Argument, ordered, sequence_tests};
use super::matching::{Test, visit_args, visit_capacity};
use super::*;

#[derive(Clone, FrameRootTrace)]
pub(super) enum Branches {
    Ready(Vec<Vec<Test>>),
    Lengths(Box<Lengths>),
    Partitions(Box<super::partitions::Partitions>),
}

#[derive(Clone, FrameRootTrace)]
pub(super) struct Lengths {
    spec: CompiledSequencePattern,
    rest: Vec<MatcherArg>,
    parts: SharedArgs,
    next: Option<usize>,
    end: usize,
}

impl Branches {
    pub(super) fn lengths(
        spec: CompiledSequencePattern,
        rest: Vec<MatcherArg>,
        parts: SharedArgs,
        max: usize,
    ) -> Self {
        let (first, end) = match spec.greediness {
            SequenceGreediness::Shortest => (spec.min_len, max),
            SequenceGreediness::Longest => (max, spec.min_len),
        };
        Self::Lengths(Box::new(Lengths {
            spec,
            rest,
            parts,
            next: Some(first),
            end,
        }))
    }

    pub(super) fn pop(&mut self) -> Option<Vec<Test>> {
        match self {
            Self::Ready(branches) => branches.pop(),
            Self::Partitions(cursor) => cursor.pop(),
            Self::Lengths(plan) => {
                let len = plan.next?;
                plan.next = if len < plan.end {
                    Some(len + 1)
                } else if len > plan.end {
                    Some(len - 1)
                } else {
                    None
                };
                let mut tests = sequence_tests(&plan.spec, &plan.parts[..len]);
                tests.push(ordered(
                    plan.rest.clone(),
                    plan.parts[len..].to_vec().into(),
                ));
                Some(tests)
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Ready(branches) => branches.is_empty(),
            Self::Partitions(cursor) => cursor.is_empty(),
            Self::Lengths(plan) => plan.next.is_none(),
        }
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Partitions(cursor) => cursor.visit_capacity(v),
            Self::Ready(branches) => {
                v.visit_vm_capacity(branches.capacity(), size_of::<Vec<Test>>());
                for tests in branches {
                    visit_tests(tests, v);
                }
            }
            Self::Lengths(plan) => {
                v.visit_vm_capacity(1, size_of::<Lengths>());
                v.visit_vm_capacity(
                    plan.spec.checks.capacity(),
                    size_of::<SequencePatternCheck>(),
                );
                visit_capacity(&plan.spec.matcher, v);
                visit_args(&plan.rest, v);
            }
        }
    }
}

pub(super) fn visit_tests(tests: &Vec<Test>, v: &mut dyn FrameRootVisitor) {
    v.visit_vm_capacity(tests.capacity(), size_of::<Test>());
    for test in tests {
        test.visit_capacity(v);
    }
}

impl Test {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Node(node, _) | Self::Item(node, _) => visit_capacity(node, v),
            Self::Restore(saved) => {
                v.visit_vm_capacity(saved.capacity(), size_of::<(Symbol, Expr)>())
            }
            Self::ScopedGuard(_, scope) => v.visit_vm_capacity(
                scope.explicit().capacity(),
                size_of::<crate::runtime::options::SymbolOptionEntry>(),
            ),
            Self::Argument(arg) => {
                v.visit_vm_capacity(1, size_of::<Argument>());
                match arg.as_ref() {
                    Argument::Ordered(args, ..) => {
                        matching::visit_arg_storage(args.iter(), args.capacity(), v)
                    }
                    Argument::Attributed(_, args, _) => visit_args(args, v),
                    Argument::Keys(entries, candidates) => {
                        v.visit_vm_capacity(
                            entries.capacity(),
                            size_of::<(MatcherNode, MatcherNode, bool)>(),
                        );
                        v.visit_vm_capacity(
                            candidates.capacity(),
                            size_of::<AssociationEntryForm>(),
                        );
                        for (key, value, _) in entries {
                            visit_capacity(key, v);
                            visit_capacity(value, v);
                        }
                    }
                    Argument::Retry(branches, saved) => {
                        v.visit_vm_capacity(saved.capacity(), size_of::<(Symbol, Expr)>());
                        branches.visit_capacity(v);
                    }
                    Argument::Except(node, _, saved) => {
                        v.visit_vm_capacity(saved.capacity(), size_of::<(Symbol, Expr)>());
                        visit_capacity(node, v);
                    }
                    Argument::Optional(_, CompiledOptionalPattern { inner, .. })
                    | Argument::DefaultValue(_, inner, _) => {
                        v.visit_vm_capacity(1, size_of::<MatcherArg>());
                        super::matching::visit_arg(inner, v);
                    }
                    Argument::DefaultGuards(_, rest) => {
                        v.visit_vm_capacity(rest.capacity(), size_of::<(Expr, SharedArgs)>())
                    }
                }
            }
            Self::Bind(_, _)
            | Self::Guard(_)
            | Self::DefaultGuard(_)
            | Self::MatchLimit
            | Self::Predicate(_, _)
            | Self::Answer(_)
            | Self::ArityMismatch => (),
        }
    }
}
