//! Compile the private runtime workers here, away from both evaluation
//! and the ordinary host request paths. Only the host uses this boundary.

use rum_runtime::{BuiltinRegistrations, Session};

#[doc(hidden)]
#[cold]
#[inline(never)]
pub fn capture(source: &Session, automatic_core: bool) -> BuiltinRegistrations {
    BuiltinRegistrations::capture(source, automatic_core)
}

#[doc(hidden)]
#[cold]
#[inline(never)]
pub fn apply(
    registrations: &BuiltinRegistrations,
    stage: &mut Session,
) -> Result<(), &'static str> {
    registrations.apply(stage)
}

#[doc(hidden)]
#[cold]
#[inline(never)]
pub fn encode(session: &Session) -> Result<Vec<u8>, &'static str> {
    session.encode_binary_snapshot()
}

#[doc(hidden)]
#[cold]
#[inline(never)]
pub fn import(stage: Session, bytes: &[u8]) -> Result<Session, &'static str> {
    stage.import_binary_snapshot(bytes)
}
