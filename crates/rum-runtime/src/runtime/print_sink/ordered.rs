//! Nontransactional CLI output. The sink closure owns no queue. A line
//! behind a message waits on the Session until a safe publication cut.
use crate::runtime::debug_tools::resources::MemoryOwner;
use crate::runtime::{EvalError, OutputMark, OutputStamp, PrintSink, Session};
use std::collections::VecDeque;

pub(in crate::runtime) struct OrderedWriter {
    pub(in crate::runtime) through: OutputMark,
    pub(in crate::runtime) queued: VecDeque<(OutputStamp, String)>,
    payload: usize,
    limit: usize,
}

impl OrderedWriter {
    fn slots(&self) -> usize {
        self.queued.capacity() * size_of::<(OutputStamp, String)>()
    }

    // Reserve a known number of slots, accounting for spare capacity too.
    // Neither admission nor a pause rescans the blocked payload.
    fn growth(&self, line: &String) -> Result<(usize, usize), EvalError> {
        let extra = if self.queued.len() == self.queued.capacity() {
            self.queued.capacity().max(1)
        } else {
            0
        };
        let bytes = extra * size_of::<(OutputStamp, String)>() + line.capacity();
        if self
            .slots()
            .saturating_add(self.payload)
            .saturating_add(bytes)
            > self.limit
        {
            return Err(EvalError::MemoryConstraintExceeded { limit: self.limit });
        }
        Ok((extra, bytes))
    }

    /// Deliver safe lines in order and release the corresponding owner
    /// charge. A partially drained queue still owns its full slot capacity.
    pub(in crate::runtime) fn drain(
        &mut self,
        safe: OutputMark,
        mut accept: impl FnMut(String),
    ) -> usize {
        let mut released = 0;
        while self.queued.front().is_some_and(|(at, _)| at.mark() <= safe) {
            if let Some((_, line)) = self.queued.pop_front() {
                released += line.capacity();
                accept(line);
            }
        }
        self.payload -= released;
        if self.queued.is_empty() {
            released += self.slots();
            self.queued = VecDeque::new();
        }
        released
    }
}

impl Session {
    /// Exclusive adapter sink. Immediate writes do not appear in the report.
    /// Drain each returned suffix before re-entering the session. The byte
    /// limit covers queued slot and string capacities. Returns false on a
    /// conflicting sink or wait, leaving the previous destination untouched.
    #[doc(hidden)]
    pub fn set_ordered_print_sink(&mut self, sink: Box<dyn PrintSink>, limit: usize) -> bool {
        if self.print_sink.is_some()
            || self.ordered_writer.is_some()
            || self.pending_request.is_some()
            || self.pending_suspension_generation().is_some()
        {
            return false;
        }
        self.set_print_sink(sink);
        self.ordered_writer = Some(Box::new(OrderedWriter {
            through: self.output_mark(),
            queued: VecDeque::new(),
            payload: 0,
            limit,
        }));
        self.refresh_memory_owner(MemoryOwner::OrderedWriter);
        true
    }

    pub(in crate::runtime) fn detach_ordered_writer(&mut self) -> bool {
        if self.ordered_writer.is_some() {
            if self.pending_request.is_some() {
                return false;
            }
            self.ordered_writer = None;
            self.refresh_memory_owner(MemoryOwner::OrderedWriter);
        }
        true
    }

    /// Suppression can release earlier lines even when a newer message
    /// blocks this print. Free their slots before testing the byte limit.
    pub(in crate::runtime) fn queue_blocked_print(
        &mut self,
        line: String,
    ) -> Result<Option<String>, EvalError> {
        let at = self.next_output_stamp();
        let (Some(writer), Some(sink)) = (&mut self.ordered_writer, &mut self.print_sink) else {
            return Ok(Some(line));
        };
        let restoring = !self.load_stack.is_empty() && !writer.queued.is_empty();
        let safe = if restoring {
            writer.through
        } else {
            self.messages.before_withheld(writer.through, at.before())
        };
        let released = if writer
            .queued
            .front()
            .is_some_and(|(at, _)| at.mark() <= safe)
        {
            writer.drain(safe, |text| sink.print_line(&text))
        } else {
            0
        };
        let blocked = (safe != at.before()).then(|| writer.growth(&line));
        if released != 0 {
            self.release_memory_owner(MemoryOwner::OrderedWriter, released);
        }
        let Some(growth) = blocked else {
            return Ok(Some(line));
        };
        let (extra, bytes) = growth?;
        self.enforce_active_memory_limit_for_projected_bytes(bytes)?;
        let Some(writer) = &mut self.ordered_writer else {
            return Ok(Some(line));
        };
        writer.queued.try_reserve_exact(extra).map_err(|_| {
            EvalError::MemoryConstraintExceeded {
                limit: writer.limit,
            }
        })?;
        writer.payload += line.capacity();
        writer.queued.push_back((at, line));
        self.charge_memory_owner(MemoryOwner::OrderedWriter, bytes);
        Ok(None)
    }
}
