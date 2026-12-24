//! Committed request order. Tags refer to payloads already owned by the outcome.
//! Stamps never cross the response boundary.
use super::super::*;
use crate::runtime::suspension::trace::{FrameRootTrace, FrameRootVisitor};
use std::collections::VecDeque;

/// One committed occurrence. Equal values are distinct occurrences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputEvent<'a, M = RuntimeMessage> {
    Print(&'a str),
    Message(&'a M),
}

/// The two cumulative buffers of a runtime or adapter outcome.
pub trait OutputChannels {
    type Message;
    /// Returns the original arrays, including any public but deferred items.
    fn output_channels(&self) -> (&[String], &[Self::Message]);
}

impl OutputChannels for Result<SessionEvalResponse, SessionRequestFailure> {
    type Message = RuntimeMessage;
    fn output_channels(&self) -> (&[String], &[RuntimeMessage]) {
        match self {
            Ok(value) => (&value.prints, &value.messages),
            Err(failure) => (&failure.prints, &failure.messages),
        }
    }
}

/// An ordinary request outcome and its cumulative, committed stream prefix.
///
/// Render the suffix of [`Self::events`] since the preceding pause, then the
/// trace delta, then any result or error. The separate arrays can run ahead of
/// this view when an earlier provisional item can still surface. A new request
/// starts at zero. Rejected admissions and synthetic failures have no prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ordered<T> {
    outcome: T,
    committed: Vec<Occurrence>,
    implicit_cancel: bool,
}

impl<T> Ordered<T> {
    /// Borrows the unmodified outcome (including its legacy channel arrays).
    pub fn outcome(&self) -> &T {
        &self.outcome
    }

    /// Discards the order and returns the ordinary outcome.
    pub fn into_outcome(self) -> T {
        self.outcome
    }

    /// Number of committed print and message occurrences.
    pub fn event_count(&self) -> usize {
        self.committed.len()
    }

    /// A synthetic outcome with no request publication.
    #[doc(hidden)]
    pub fn unpublished(outcome: T) -> Self {
        Self {
            outcome,
            committed: Vec::new(),
            implicit_cancel: false,
        }
    }

    /// Adapter conversion preserving both channel arrays position for position.
    #[doc(hidden)]
    pub fn map_outcome<U>(self, convert: impl FnOnce(T) -> U) -> Ordered<U> {
        Ordered {
            outcome: convert(self.outcome),
            committed: self.committed,
            implicit_cancel: self.implicit_cancel,
        }
    }

    /// True only when retirement actually appended the trailing runtime notice.
    #[doc(hidden)]
    pub fn has_implicit_cancel(&self) -> bool {
        self.implicit_cancel
    }

    /// For adapters replacing an internal cancellation with an input error.
    /// The adapter removes the corresponding last message during conversion.
    #[doc(hidden)]
    pub fn omit_implicit_cancel(mut self) -> Self {
        if self.implicit_cancel {
            self.committed.pop();
            self.implicit_cancel = false;
        }
        self
    }
}

impl<T: OutputChannels> Ordered<T> {
    /// Borrows one committed event by its zero-based position.
    pub fn event(&self, index: usize) -> Option<OutputEvent<'_, T::Message>> {
        self.committed.get(index)?.borrow(&self.outcome)
    }

    /// All committed events in original emission order. No trace or result.
    pub fn events(&self) -> impl DoubleEndedIterator<Item = OutputEvent<'_, T::Message>> {
        self.events_from(0)
    }

    /// The suffix following `seen` committed events, without replaying the prefix.
    pub fn events_from(
        &self,
        seen: usize,
    ) -> impl DoubleEndedIterator<Item = OutputEvent<'_, T::Message>> {
        self.committed
            .get(seen..)
            .unwrap_or_default()
            .iter()
            .filter_map(|position| position.borrow(&self.outcome))
    }
}

// A Vec of either payload type has strictly fewer than isize::MAX elements.
// The low bit therefore fits beside the entire per-channel ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Occurrence(usize);

impl Occurrence {
    pub(in crate::runtime) fn print(index: usize) -> Self {
        Self(index << 1)
    }

    pub(in crate::runtime) fn message(index: usize) -> Self {
        Self((index << 1) | 1)
    }

    fn borrow<T: OutputChannels>(self, value: &T) -> Option<OutputEvent<'_, T::Message>> {
        let (prints, messages) = value.output_channels();
        let index = self.0 >> 1;
        if self.0 & 1 == 0 {
            prints.get(index).map(|line| OutputEvent::Print(line))
        } else {
            messages.get(index).map(OutputEvent::Message)
        }
    }
}

/// Public occurrences awaiting an earlier unresolved item. A restore can
/// truncate the session log while this ordinal remains in the raw report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Deferred {
    pub(in crate::runtime) at: OutputMark,
    pub(in crate::runtime) position: Occurrence,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct StreamOrder {
    pub(in crate::runtime) committed: Vec<Occurrence>,
    pub(in crate::runtime) prints: VecDeque<Deferred>,
    pub(in crate::runtime) messages: VecDeque<Deferred>,
    pub(in crate::runtime) implicit_cancel: bool,
}

impl StreamOrder {
    pub(in crate::runtime) fn finish<T>(self, outcome: T) -> Ordered<T> {
        Ordered {
            outcome,
            committed: self.committed,
            implicit_cancel: self.implicit_cancel,
        }
    }

    /// Only the committed prefix is copied into the returned pause. The
    /// pending report keeps both original queues and their capacity.
    pub(in crate::runtime) fn park(&mut self) -> Self {
        let mut parked = std::mem::take(self);
        self.committed.clone_from(&parked.committed);
        parked.implicit_cancel = false;
        parked
    }
}
