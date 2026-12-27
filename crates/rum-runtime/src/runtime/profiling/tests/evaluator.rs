use super::{PHASE_LIFO, PhaseKey};
use crate::runtime::Session;

// The #[path] in logical/mod.rs makes child paths relative to tests/.
#[path = "evaluator/callbacks.rs"]
mod callbacks;
#[path = "evaluator/context.rs"]
mod context;
#[path = "evaluator/entry_routes.rs"]
mod entry_routes;
#[path = "evaluator/paused_carrier.rs"]
mod paused_carrier;
#[path = "evaluator/phases.rs"]
mod phases;
#[path = "evaluator/support.rs"]
mod support;

// Shared by the nested resume test and its registered callback.
thread_local! {
    static LP660_NESTED: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) };
}
