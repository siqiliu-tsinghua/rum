//! Snapshot of the previous finalizer's wire construction. Compare it
//! with the independent typed-slot encoder in the registry tests.
use super::*;
use crate::runtime::kernel_api::{AccumulatorChain, AccumulatorChainNode};
use std::sync::Arc;

#[derive(Clone, FrameRootTrace)]
struct UnevaluatedRestoreAccumulator {
    prefix: Arc<[(usize, Expr)]>,
    tail: AccumulatorChain<UnevaluatedRestoreNode>,
    len: usize,
}

#[derive(FrameRootTrace, AccumulatorChainNode)]
struct UnevaluatedRestoreNode {
    #[accumulator_link]
    previous: AccumulatorChain<UnevaluatedRestoreNode>,
    value: (usize, Expr),
}

struct SuspendedPreparedCallArguments {
    evaluated_args: PreparedArgumentAccumulator,
    unevaluated_restores: Option<UnevaluatedRestoreAccumulator>,
}

impl UnevaluatedRestoreAccumulator {
    fn freeze(values: Vec<(usize, Expr)>) -> Self {
        let len = values.len();
        Self {
            prefix: Arc::from(values),
            tail: AccumulatorChain::default(),
            len,
        }
    }

    fn appended(&self, value: (usize, Expr)) -> Self {
        Self {
            prefix: self.prefix.clone(),
            tail: AccumulatorChain::new(Some(Arc::new(UnevaluatedRestoreNode {
                previous: self.tail.clone(),
                value,
            }))),
            len: self.len + 1,
        }
    }

    fn into_vec(self) -> Vec<(usize, Expr)> {
        let mut suffix = Vec::with_capacity(self.len.saturating_sub(self.prefix.len()));
        let mut node = self.tail.into_inner();
        while let Some(current) = node {
            let current = Arc::try_unwrap(current)
                .unwrap_or_else(|_| panic!("completed Unevaluated restore state must be unique"));
            suffix.push(current.value);
            node = current.previous.into_inner();
        }
        suffix.reverse();

        let mut values = self.prefix.iter().cloned().collect::<Vec<_>>();
        values.reserve(suffix.len());
        values.extend(suffix);
        values
    }
}

fn finish_suspended_prepared_call(state: SuspendedPreparedCallArguments) -> PreparedCallArguments {
    let evaluated_args = SharedArgs::new(state.evaluated_args.into_vec());
    let unevaluated_restore = state.unevaluated_restores.map(|restores| {
        Box::new(UnevaluatedRestorePlan {
            prepared_args: evaluated_args.clone(),
            wrappers: restores.into_vec(),
        })
    });
    PreparedCallArguments {
        evaluated_args,
        unevaluated_restore,
    }
}

#[cfg(test)]
pub(in crate::runtime) fn prepared_slot_finalizer_fixture(
    prepared: &PreparedCallArguments,
) -> Expr {
    finish_suspended_prepared_call(SuspendedPreparedCallArguments {
        evaluated_args: PreparedArgumentAccumulator::freeze(
            prepared.evaluated_args.iter().cloned().collect(),
        ),
        unevaluated_restores: prepared.unevaluated_restore.as_ref().map(|restore| {
            let mut acc = UnevaluatedRestoreAccumulator::freeze(Vec::new());
            for wrapper in &restore.wrappers {
                acc = acc.appended(wrapper.clone());
            }
            acc
        }),
    })
    .into_continuation_expr()
}
