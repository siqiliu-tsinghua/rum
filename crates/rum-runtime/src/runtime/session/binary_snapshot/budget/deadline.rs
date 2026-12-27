//! A single absolute deadline follows the import, including interner waits.
//! Tests can also stop a specific pass after a known number of visits.

use super::{Result, TIMEOUT};
#[cfg(test)]
use std::cell::Cell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runtime::session::binary_snapshot) enum Phase {
    Capture,
    Write,
    Baseline,
    Symbols,
    Namespace,
    Units,
    Wrapper,
    Relink,
    Value,
    Number,
    Validate,
    Dispatch,
    Identity,
    Remap,
    Intern,
    NamespaceInstall,
    UnitInstall,
    Materialize,
    DefinitionInstall,
    Normalize,
    Compare,
    Inspect,
    Matcher,
    Index,
    Attached,
    AttachedInstall,
    Metadata,
    Finish,
}

pub(in crate::runtime::session::binary_snapshot) struct Deadline<const VERSION: u16> {
    pub(in crate::runtime::session::binary_snapshot) until: Instant,
    #[cfg(test)]
    stop: Option<(Phase, Cell<usize>)>,
}

impl<const VERSION: u16> Deadline<VERSION> {
    pub(in crate::runtime::session::binary_snapshot) fn start() -> Result<Self> {
        Ok(Self {
            until: Instant::now()
                .checked_add(Duration::from_secs(2))
                .ok_or(TIMEOUT)?,
            #[cfg(test)]
            stop: None,
        })
    }

    #[cfg(test)]
    pub(in crate::runtime::session::binary_snapshot) fn expire_after(
        phase: Phase,
        visits: usize,
    ) -> Self {
        Self {
            stop: Some((phase, Cell::new(visits))),
            ..Self::start().unwrap()
        }
    }

    pub(in crate::runtime::session::binary_snapshot) fn poll(&self, _phase: Phase) -> Result<()> {
        #[cfg(test)]
        if let Some((target, remaining)) = &self.stop {
            if _phase == *target {
                remaining.set(remaining.get().checked_sub(1).ok_or(TIMEOUT)?);
            }
        }
        if Instant::now() >= self.until {
            return Err(TIMEOUT);
        }
        Ok(())
    }
}
