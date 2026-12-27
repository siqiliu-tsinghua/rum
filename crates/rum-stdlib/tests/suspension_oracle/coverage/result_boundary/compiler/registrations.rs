//! Negative controls. Instantiate each bridge pair in isolation to
//! challenge the downstream worker check independently in both modes.
use rum_runtime::Session;

#[cfg(not(codec_only))]
use rum_runtime::BuiltinRegistrations;

#[cfg(not(codec_only))]
pub fn replay(source: &Session, auto: bool, stage: &mut Session) -> Result<(), &'static str> {
    BuiltinRegistrations::capture(source, auto).apply(stage)
}

#[cfg(codec_only)]
pub fn transfer(source: &Session, stage: Session) -> Result<Session, &'static str> {
    stage.import_binary_snapshot(&source.encode_binary_snapshot()?)
}
