//! Binary image boundaries. Staging never borrows the live request.

use super::snapshot_bridge;
use super::{
    HostFailure, HostFailureCode, HostSession, panic_failure, panic_payload_message,
    synthesized_host_failure,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

impl HostSession {
    /// Encodes visible definitions as a binary v1 image, even while blocked.
    ///
    /// The image includes own, up, down and sub values, delay and guards,
    /// attached attributes, options, syntax information and message templates,
    /// symbol identities, reservations and the generated-name high-water mark.
    /// Supported sealed packages carry their registration defaults for private
    /// state. Standalone metadata, installed handlers, PRNG position, queues
    /// and continuations are omitted.
    ///
    /// Unsupported state (including a dynamic sealed initializer) or an image
    /// limit returns [`HostFailureCode::Other`] without changing this session.
    pub fn snapshot_to_bytes(&self) -> Result<Vec<u8>, HostFailure> {
        snapshot_bridge::encode(&self.session).map_err(|reason| {
            synthesized_host_failure(
                HostFailureCode::Other,
                format!("snapshot export failed: {reason}"),
            )
        })
    }

    /// Atomically replaces user state from a binary v1 image.
    ///
    /// Only [`Self::snapshot_to_bytes`] images are accepted. Source text,
    /// including empty input, is rejected. A fresh session uses the target's
    /// configured limits, providers, capability policy and optional core,
    /// plus registrations captured at build or [`Self::reset`]. Import never
    /// invokes installer callbacks, evaluates guest code or requests input.
    /// Treat stored rules as untrusted code when later used under that policy.
    ///
    /// Success discards pending work without guest cleanup, invalidates old
    /// handles, and clears poison, queued input and the print sink. Ordinary
    /// failures return [`HostFailureCode::Other`] with empty output channels
    /// and leave the target intact. Process-wide interned text and fresh IDs
    /// can survive a late failure. A caught panic poisons the session.
    ///
    /// V1 limits include 16 MiB per image, 128 MiB for staging and a
    /// cooperative two-second codec deadline. Tighter target memory, integer,
    /// stack and positive recursion limits apply. Zero recursion disables
    /// evaluation but still permits import. See the embedding guide for the
    /// full bounds and the separate runtime source APIs.
    pub fn restore_from_bytes(&mut self, bytes: &[u8]) -> Result<(), HostFailure> {
        // The evaluation guard also finishes request deadlines. A failed
        // import must leave even an unreported or queued wait untouched.
        match catch_unwind(AssertUnwindSafe(|| self.import_snapshot(bytes))) {
            Ok(result) => result.map_err(|reason| {
                synthesized_host_failure(
                    HostFailureCode::Other,
                    format!("snapshot restore failed: {reason}"),
                )
            }),
            Err(payload) => {
                self.clear_owned_eval_timeout();
                self.poisoned = true;
                Err(panic_failure(panic_payload_message(&*payload)))
            }
        }
    }

    fn import_snapshot(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        let mut stage = Self::configured_session(&self.config);
        if let Some(registrations) = &self.registrations {
            snapshot_bridge::apply(registrations, &mut stage)?;
        }
        self.session = snapshot_bridge::import(stage, bytes)?;
        self.owns_eval_timeout = false;
        self.poisoned = false;
        Ok(())
    }
}
