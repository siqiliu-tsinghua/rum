//! One fixed set of rows, moved through a real wait. No history of cell
//! updates is needed. The row shapes do not change after construction.
use super::*;
use std::sync::Mutex;

pub(super) type Rows = Vec<Vec<bool>>;

pub(super) fn storage(m: usize, n: usize) -> Option<usize> {
    m.checked_mul(size_of::<Vec<bool>>())?
        .checked_add(m.checked_mul(n)?.checked_mul(size_of::<bool>())?)
}

pub(super) fn actual(rows: &Rows) -> Option<usize> {
    let headers = rows.capacity().checked_mul(size_of::<Vec<bool>>())?;
    rows.iter().try_fold(headers, |bytes, row| {
        bytes.checked_add(row.capacity().checked_mul(size_of::<bool>())?)
    })
}

pub(super) fn allocate(_s: &mut Session, m: usize, n: usize) -> Rows {
    #[cfg(test)]
    _s.test_note_relation("allocate", m, n);
    // In particular, zero rows must not allocate even one temporary row.
    let rows: Rows = (0..m).map(|_| vec![false; n]).collect();
    #[cfg(test)]
    _s.test_note_relation(
        "allocated",
        rows.capacity(),
        rows.iter().map(Vec::capacity).sum(),
    );
    rows
}

pub(super) fn visit(rows: &Rows, v: &mut dyn FrameRootVisitor) {
    v.visit_vm_capacity(rows.capacity(), size_of::<Vec<bool>>());
    for row in rows {
        v.visit_vm_capacity(row.capacity(), size_of::<bool>());
    }
}

/// A receiver is shared with the resuming queue until its callback returns.
/// Taking the scalar payload leaves the argument and rule roots in the queue.
/// No lock or borrow of the rows survives into a guest call.
pub(super) struct ParkedMatches(Mutex<Option<Rows>>);

impl ParkedMatches {
    pub(super) fn new(rows: Rows) -> Self {
        Self(Mutex::new(Some(rows)))
    }

    pub(super) fn take(&self) -> Result<Rows, EvalError> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| EvalError::VmError("comparison matrix already consumed".into()))
    }
}

impl FrameRootTrace for ParkedMatches {
    fn trace_roots(&self, v: &mut dyn FrameRootVisitor) {
        if let Some(rows) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            visit(rows, v);
        }
    }
}
