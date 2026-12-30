//! Publication uses the same independent cuts as the raw request arrays.
//! A pending capture can withhold either family without withholding trace.
use super::*;
use crate::runtime::accounting_mode::{AccountingShadow, Mode, RetentionLease};
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::collections::VecDeque;

impl Session {
    pub(super) fn publish_reported_now(
        &mut self,
        delivery: OrderCollector<'_>,
        reported: &mut ReportedOutput,
    ) {
        self.publish_reported_boundary(delivery, reported, OutputBoundary::default());
    }

    pub(super) fn publish_reported_boundary(
        &mut self,
        delivery: OrderCollector<'_>,
        reported: &mut ReportedOutput,
        boundary: OutputBoundary,
    ) {
        let now = self.output_mark();
        let through_messages = boundary.messages.unwrap_or(now);
        let mut through_prints = boundary.prints.unwrap_or(now);
        if let Some(order) = delivery {
            // An active file or value trial can restore a snapshot. Keep the
            // lesser cut there. Elsewhere capture settlement can only discard
            // a suffix or filter it in place. No missing earlier occurrence
            // can reappear, so an empty mark need not delay a prompt print.
            let restoring = self.value_q_effect_suppression_active || !self.load_stack.is_empty();
            let message_cut = if restoring {
                through_messages
            } else {
                self.messages.before_withheld(through_messages, now)
            };
            let messages = occurrences(
                self.messages
                    .stamped_between(reported.published.messages, through_messages),
                reported.messages.len(),
                Occurrence::message,
            );
            let start = reported.prints.len();
            if let Some(writer) = &mut self.ordered_writer {
                // External prints cannot be rolled back. A private trial's
                // transactional prints never belong to this destination.
                let lines = writer
                    .queued
                    .iter()
                    .take_while(|(at, _)| at.mark() <= message_cut);
                order.merge(
                    message_cut,
                    occurrences(lines, start, Occurrence::print),
                    messages,
                );
                writer.through = writer.through.max(through_messages);
                let released = writer.drain(message_cut, |line| reported.prints.push(line));
                if released > 0 {
                    self.release_memory_owner(MemoryOwner::OrderedWriter, released);
                }
                through_prints = reported.published.prints;
            } else {
                let print_cut = if restoring {
                    through_prints
                } else {
                    self.prints.before_withheld(through_prints, now)
                };
                let prints = self
                    .prints
                    .stamped_between(reported.published.prints, through_prints);
                order.merge(
                    message_cut.min(print_cut),
                    occurrences(prints, start, Occurrence::print),
                    messages,
                );
            }
        }
        reported.publish(
            &self.messages,
            &self.prints,
            &self.trace_events,
            through_messages,
            through_prints,
            boundary.trace.unwrap_or(now),
        );
    }

    /// Lease the ordered report and order buffers before removing the parked
    /// owner. The receipt covers the entire wake, including any trace lent to
    /// the active root visitor and a nested MemoryConstrained armed on resume.
    pub(super) fn ordered_report_lease(&mut self) -> Option<RetentionLease> {
        let pending = self.pending_request.as_ref()?;
        let order = pending.order()?;
        let reported = &pending.report().reported;
        if order.committed.capacity() == 0
            && order.prints.capacity() == 0
            && order.messages.capacity() == 0
            && reported.trace.capacity() == 0
        {
            return None;
        }
        let bytes = self
            .walked_memory_owner_bytes(MemoryOwner::PendingRequest)
            .checked_sub(size_of::<PendingRequest>() + size_of::<PendingReport>());
        let mut lease = AccountingShadow::receipt(self);
        AccountingShadow::resize(&mut lease, || bytes);
        Some(lease)
    }
}

fn occurrences<'a, T: 'a>(
    items: impl IntoIterator<Item = &'a (OutputStamp, T)> + 'a,
    start: usize,
    position: fn(usize) -> Occurrence,
) -> impl Iterator<Item = Deferred> + 'a {
    items
        .into_iter()
        .enumerate()
        .map(move |(index, (stamp, _))| Deferred {
            at: stamp.mark(),
            position: position(start + index),
        })
}

// Old deferred items precede the newly published range of their own channel.
// Only inspect the front of an unresolved suffix. Never re-merge its tail.
fn visible<'a>(
    waiting: &'a mut VecDeque<Deferred>,
    new: impl Iterator<Item = Deferred> + 'a,
    safe: OutputMark,
) -> impl Iterator<Item = Deferred> + 'a {
    let mut new = new.peekable();
    std::iter::from_fn(move || {
        if let Some(front) = waiting.front() {
            if front.at <= safe {
                return waiting.pop_front();
            }
        } else if new.peek().is_some_and(|item| item.at <= safe) {
            return new.next();
        }
        waiting.extend(new.by_ref());
        None
    })
}

impl StreamOrder {
    fn merge(
        &mut self,
        safe: OutputMark,
        prints: impl Iterator<Item = Deferred>,
        messages: impl Iterator<Item = Deferred>,
    ) {
        let mut prints = visible(&mut self.prints, prints, safe).peekable();
        let mut messages = visible(&mut self.messages, messages, safe).peekable();
        while let (Some(print), Some(message)) = (prints.peek(), messages.peek()) {
            if print.at < message.at {
                self.committed.push(print.position);
                prints.next();
            } else {
                self.committed.push(message.position);
                messages.next();
            }
        }
        self.committed
            .extend(prints.chain(messages).map(|item| item.position));
    }
}

#[cfg(test)]
#[test]
fn ordered_empty_pause_skips_history_searches() {
    let mut session = Session::empty();
    for _ in 0..64 {
        session.push_accounted_prints("old".into());
    }
    let mark = session.output_mark();
    let mut report = ReportedOutput::at(mark);
    let mut order = StreamOrder::default();
    // A later clock with no new public output exercises the guard, not just
    // the equal-mark shortcut. Also verify the counter on a positive control.
    session.next_output_stamp();
    RANGE_SEARCHES.set(0);
    session.publish_reported_boundary(
        Some(&mut order),
        &mut report,
        OutputBoundary::messages(mark),
    );
    assert!(report.prints.is_empty() && report.messages.is_empty());
    assert_eq!(
        RANGE_SEARCHES.get(),
        0,
        "Q1 empty pause must not search history"
    );
    session.push_accounted_prints("new".into());
    session.publish_reported_now(Some(&mut order), &mut report);
    assert_eq!(report.prints, ["new"]);
    assert!(RANGE_SEARCHES.get() > 0);
}

#[cfg(test)]
#[test]
fn ordered_deferred_message_uses_its_public_ordinal_across_rollback() {
    // Symmetric cut to Check. A private print precedes a public message.
    // Roll back the session list containing that message, settle the print
    // and emit an identical message. Trace's older cut must not hold either.
    let mut s = Session::empty();
    let mark = s.output_mark();
    let mut report = ReportedOutput::at(mark);
    let mut order = StreamOrder::default();
    s.push_accounted_prints("p".into());
    s.push_message_unchecked("General", "stop", "msg");
    s.publish_reported_boundary(
        Some(&mut order),
        &mut report,
        OutputBoundary::all(mark, s.output_mark(), mark),
    );
    assert_eq!(report.messages.len(), 1);
    assert!(report.prints.is_empty() && order.committed.is_empty());
    assert_eq!(order.messages.len(), 1);
    s.messages.truncate_after(mark);
    s.push_message_unchecked("General", "stop", "msg");
    s.publish_reported_boundary(Some(&mut order), &mut report, OutputBoundary::trace(mark));
    assert_eq!(report.prints, ["p"]);
    assert_eq!(report.messages.len(), 2);
    assert_eq!(report.messages[0], report.messages[1]);
    assert!(order.messages.is_empty());
    assert_eq!(
        order.committed,
        [
            Occurrence::print(0),
            Occurrence::message(0),
            Occurrence::message(1)
        ],
    );
}
