//! The VM consumes expression and state slots in one ordered worklist.
use std::mem::{size_of, size_of_val};

use super::adapter::ErasedFrame;
use super::*;
use crate::runtime::vm::boundary::ValueSlot;

#[derive(Clone)]
pub(in crate::runtime::suspension) enum Entry {
    Value(ValueSlot),
    Typed(Arc<dyn ErasedFrame>),
    #[cfg(any(test, feature = "test-continuation-slots"))]
    CheckedValue,
}

pub(in crate::runtime::suspension) enum EntryRef<'a> {
    Value(&'a ValueSlot),
    Typed(&'a Arc<dyn ErasedFrame>),
    #[cfg(any(test, feature = "test-continuation-slots"))]
    CheckedValue,
}

impl Entry {
    pub(in crate::runtime::suspension) fn output_boundary(&self) -> OutputBoundary {
        match self {
            Self::Value(ValueSlot::Native(frame)) => frame.output_boundary(),
            Self::Value(ValueSlot::Vm(frame)) => frame.output_boundary(),
            Self::Typed(frame) => frame.output_boundary(),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => OutputBoundary::default(),
        }
    }

    pub(in crate::runtime::suspension) fn abandon(
        self,
        context: &mut AbandonmentContext<'_>,
    ) -> FrameAbandonAction {
        match self {
            Self::Value(ValueSlot::Native(frame)) => frame.abandon(context),
            Self::Value(ValueSlot::Vm(frame)) => frame.abandon(context),
            Self::Typed(frame) => frame.abandon(context),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => FrameAbandonAction::Discard,
        }
    }

    #[inline]
    pub(in crate::runtime::suspension) fn as_ref(&self) -> EntryRef<'_> {
        match self {
            Self::Value(frame) => EntryRef::Value(frame),
            Self::Typed(frame) => EntryRef::Typed(frame),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => EntryRef::CheckedValue,
        }
    }
}

impl EntryRef<'_> {
    pub(in crate::runtime::suspension) fn is_check(&self) -> bool {
        #[cfg(any(test, feature = "test-continuation-slots"))]
        if matches!(self, Self::CheckedValue) {
            return true;
        }
        false
    }

    pub(in crate::runtime::suspension) fn output_boundary(&self) -> OutputBoundary {
        match self {
            Self::Value(ValueSlot::Native(frame)) => frame.output_boundary(),
            Self::Value(ValueSlot::Vm(frame)) => frame.output_boundary(),
            Self::Typed(frame) => frame.output_boundary(),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => OutputBoundary::default(),
        }
    }

    pub(in crate::runtime::suspension) fn trace_roots(&self, visitor: &mut dyn FrameRootVisitor) {
        match self {
            Self::Value(ValueSlot::Native(frame)) => frame.trace_roots(visitor),
            Self::Value(ValueSlot::Vm(frame)) => frame.trace_roots(visitor),
            Self::Typed(frame) => frame.trace_roots(visitor),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => {}
        }
    }

    pub(in crate::runtime::suspension) fn allocation_bytes(&self) -> usize {
        let header = 2 * size_of::<usize>();
        match self {
            Self::Value(ValueSlot::Native(frame)) => {
                header.saturating_add(size_of_val(frame.as_ref()))
            }
            Self::Value(ValueSlot::Vm(frame)) => header.saturating_add(size_of_val(frame.as_ref())),
            Self::Typed(frame) => header
                .saturating_add(size_of_val(frame.as_ref()))
                .saturating_add(header)
                .saturating_add(size_of_val(frame.inner_frame())),
            #[cfg(any(test, feature = "test-continuation-slots"))]
            Self::CheckedValue => 0,
        }
    }
}
