//! Bytecode evaluation and per-session VM state.
#![forbid(unsafe_code)]

use super::{BuiltinSpec, EvalError, Session, Symbol};

pub(in crate::runtime) mod boundary;
pub(super) mod bytecode;
mod catalog;
pub mod comparison;
mod control;
mod dispatch;
pub(in crate::runtime) use dispatch::admitted;
pub mod feedback;
pub(super) mod frames;
pub(in crate::runtime) mod guest;
pub mod lazy;
pub mod loops;
pub(super) mod machine;
#[cfg(any(test, feature = "test-continuation-slots"))]
pub(in crate::runtime) mod oracle;
mod pause;
pub mod prepared;
pub mod reconstruct;
mod resources;
pub(in crate::runtime) mod retirement;
pub mod scope;
mod trace;

pub use pause::VmPauseHandle;

const BUILTINS: &[&str] = &[
    "CompoundExpression",
    "Map",
    "Scan",
    "Plus",
    "InputString",
    "If",
    "Which",
    "And",
    "Or",
    "Nand",
    "Nor",
    "Total",
    "Input",
    "Function",
    "Print",
    "Times",
    "Equal",
    "Less",
    "LessEqual",
    "Min",
    "IntegerQ",
    "OddQ",
    "EvenQ",
    "Throw",
    "Sequence",
    "Association",
    "Subtract",
    "Divide",
    "Length",
    "SameQ",
    "DownValues",
    "OwnValues",
    "UpValues",
    "Identity",
    "Reverse",
    "Unequal",
    "ToUpperCase",
    "Power",
    "Mod",
    "Greater",
    "Values",
];

mod routes;
pub use routes::BuiltinRegistrations;

/// A replacement withdraws its instruction until the stdlib installs
/// the binding again. Each new session owns a fresh registration table.
#[derive(Default)]
pub(in crate::runtime) struct Engine {
    debug: pause::DebugControl,
    feedback: Option<feedback::Driver>,
    association: Option<prepared::AssociationDriver>,
    array_plan: Option<reconstruct::ArrayPlan>,
    library: Option<reconstruct::library::Driver>,
    iterator_preflight: Option<loops::Preflight>,
}

impl Session {
    #[inline(always)]
    pub(super) fn discard_nested_input(&mut self) {
        self.detach_native_child();
        self.abandon_pending_suspension(super::AbandonReason::HelperBestEffortDiscard);
    }

    #[inline]
    pub(super) fn registering_builtin(&mut self, spec: &BuiltinSpec) -> Symbol {
        let symbol = Symbol::system(spec.name);
        let debug = &mut self.engine.debug;
        let bytes = debug.bindings.bytes();
        debug
            .bindings
            .withdraw(symbol, *spec, self.builtins.get(&symbol).copied());
        #[cfg(any(test, feature = "test-continuation-slots"))]
        debug.observers.retain(|w| !w.is_for(symbol));
        if bytes != debug.bindings.bytes() {
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::VmExecution,
            );
        }
        symbol
    }

    /// Equivalent to `Session::new`.
    #[doc(hidden)]
    pub fn new_suspension_vm() -> Self {
        Self::new()
    }

    /// Equivalent to `Session::with_config`, starting without a catalog.
    #[doc(hidden)]
    pub fn suspension_vm_with_config(config: super::SessionConfig) -> Self {
        Self::with_config(config)
    }

    #[doc(hidden)]
    pub fn install_vm_feedback_driver(&mut self, driver: feedback::Driver) {
        let debug = &mut self.engine.debug;
        debug
            .bindings
            .installed_driver(routes::DriverKind::Feedback);
        self.engine.feedback = Some(driver);
    }

    #[doc(hidden)]
    pub fn install_vm_association_driver(&mut self, driver: prepared::AssociationDriver) {
        let debug = &mut self.engine.debug;
        debug
            .bindings
            .installed_driver(routes::DriverKind::Association);
        self.engine.association = Some(driver);
    }

    /// The trusted stdlib installation attests only its own writes. A host
    /// extension already in the session must not inherit a catalog grant.
    #[doc(hidden)]
    #[inline(always)]
    pub fn bind_core_vm_builtins(&mut self, install: fn(&mut Self)) {
        let since = self.engine.generation();
        install(self);
        self.bind_vm_catalog(since);
    }
}

pub(in crate::runtime) fn error(message: &str) -> EvalError {
    EvalError::VmError(message.to_owned())
}

impl Session {
    #[doc(hidden)]
    pub fn install_vm_cursor_driver(&mut self, driver: reconstruct::library::Driver) {
        let debug = &mut self.engine.debug;
        debug.bindings.installed_driver(routes::DriverKind::Library);
        self.engine.library = Some(driver);
    }
    #[doc(hidden)]
    pub fn install_vm_array_plan(&mut self, plan: reconstruct::ArrayPlan) {
        let debug = &mut self.engine.debug;
        debug.bindings.installed_driver(routes::DriverKind::Array);
        self.engine.array_plan = Some(plan);
    }
}

impl Session {
    pub(in crate::runtime) fn poll_vm_wake(&self) -> Result<(), EvalError> {
        resources::poll_interrupt(self)?;
        self.enforce_active_time_limit()
    }

    fn vm_witness_admitted(&self, name: Symbol) -> bool {
        #[cfg(any(test, feature = "test-continuation-slots"))]
        {
            self.vm_is_witness(name)
        }
        #[cfg(not(any(test, feature = "test-continuation-slots")))]
        {
            let _ = name;
            false
        }
    }
}

mod profile;

mod cycles;

mod stack;
