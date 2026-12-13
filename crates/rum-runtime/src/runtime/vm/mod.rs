//! Opt-in bytecode evaluator for the admitted language subset.
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "suspension-vm"))]
use super::EvalError;
use super::{BuiltinSpec, Session, Symbol};

#[cfg(any(test, feature = "suspension-vm"))]
mod boundary;
#[cfg(any(test, feature = "suspension-vm"))]
pub(super) mod bytecode;
#[cfg(any(test, feature = "suspension-vm"))]
mod catalog;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod comparison;
#[cfg(any(test, feature = "suspension-vm"))]
mod control;
#[cfg(any(test, feature = "suspension-vm"))]
mod dispatch;
#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) use dispatch::admitted;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod feedback;
#[cfg(any(test, feature = "suspension-vm"))]
pub(super) mod frames;
#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) mod guest;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod lazy;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod loops;
#[cfg(any(test, feature = "suspension-vm"))]
pub(super) mod machine;
#[cfg(all(
    any(test, feature = "suspension-vm"),
    any(test, feature = "test-continuation-slots")
))]
pub(in crate::runtime) mod oracle;
#[cfg(any(test, feature = "suspension-vm"))]
mod pause;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod prepared;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod reconstruct;
#[cfg(any(test, feature = "suspension-vm"))]
mod resources;
#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) mod retirement;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod scope;
#[cfg(any(test, feature = "suspension-vm"))]
mod trace;

#[cfg(any(test, feature = "suspension-vm"))]
pub use pause::VmPauseHandle;

#[cfg(any(test, feature = "suspension-vm"))]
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

#[cfg(any(test, feature = "suspension-vm"))]
mod routes;

#[cfg(any(test, feature = "suspension-vm"))]
enum Mode {
    Walker,
    Vm(pause::DebugControl),
}

/// Only construction selects the mode. Replacing one of the registered
/// handlers withdraws that instruction until the stdlib installs its core again.
pub(in crate::runtime) struct Engine {
    #[cfg(any(test, feature = "suspension-vm"))]
    mode: Mode,
    #[cfg(any(test, feature = "suspension-vm"))]
    feedback: Option<feedback::Driver>,
    #[cfg(any(test, feature = "suspension-vm"))]
    association: Option<prepared::AssociationDriver>,
    #[cfg(any(test, feature = "suspension-vm"))]
    array_plan: Option<reconstruct::ArrayPlan>,
    #[cfg(any(test, feature = "suspension-vm"))]
    library: Option<reconstruct::library::Driver>,
    #[cfg(any(test, feature = "suspension-vm"))]
    iterator_preflight: Option<loops::Preflight>,
}

#[cfg(not(any(test, feature = "suspension-vm")))]
const _: () = assert!(std::mem::size_of::<Engine>() == 0);

impl Engine {
    pub(super) const WALKER: Self = Self {
        #[cfg(any(test, feature = "suspension-vm"))]
        mode: Mode::Walker,
        #[cfg(any(test, feature = "suspension-vm"))]
        feedback: None,
        #[cfg(any(test, feature = "suspension-vm"))]
        association: None,
        #[cfg(any(test, feature = "suspension-vm"))]
        array_plan: None,
        #[cfg(any(test, feature = "suspension-vm"))]
        library: None,
        #[cfg(any(test, feature = "suspension-vm"))]
        iterator_preflight: None,
    };

    #[cfg(any(test, feature = "suspension-vm"))]
    #[inline(always)]
    pub(in crate::runtime) fn enabled(&self) -> bool {
        match self.mode {
            Mode::Walker => false,
            Mode::Vm(_) => true,
        }
    }
}

impl Session {
    #[inline(always)]
    pub(super) fn discard_nested_input(&mut self) {
        #[cfg(any(test, feature = "suspension-vm"))]
        self.detach_native_child();
        self.abandon_pending_suspension(super::AbandonReason::HelperBestEffortDiscard);
    }

    #[inline]
    pub(super) fn registering_builtin(&mut self, spec: &BuiltinSpec) -> Symbol {
        let symbol = Symbol::system(spec.name);
        #[cfg(any(test, feature = "suspension-vm"))]
        if let Mode::Vm(debug) = &mut self.engine.mode {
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
        }
        symbol
    }

    /// Constructs a session pinned to the experimental bytecode evaluator.
    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn new_suspension_vm() -> Self {
        let mut session = Self::new();
        session.engine.mode = Mode::Vm(pause::DebugControl::default());
        session
    }

    /// Configured counterpart of `with_config`: no implicit kernel catalog.
    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn suspension_vm_with_config(config: super::SessionConfig) -> Self {
        let mut session = Self::with_config(config);
        session.engine.mode = Mode::Vm(pause::DebugControl::default());
        session
    }

    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn install_vm_feedback_driver(&mut self, driver: feedback::Driver) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            debug
                .bindings
                .installed_driver(routes::DriverKind::Feedback);
            self.engine.feedback = Some(driver);
        }
    }

    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn install_vm_association_driver(&mut self, driver: prepared::AssociationDriver) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            debug
                .bindings
                .installed_driver(routes::DriverKind::Association);
            self.engine.association = Some(driver);
        }
    }

    /// The trusted stdlib installation attests only its own writes. A host
    /// extension already in the session must not inherit a catalog grant.
    #[doc(hidden)]
    #[inline(always)]
    pub fn bind_core_vm_builtins(&mut self, install: fn(&mut Self)) {
        #[cfg(any(test, feature = "suspension-vm"))]
        let since = self.engine.generation();
        install(self);
        #[cfg(any(test, feature = "suspension-vm"))]
        self.bind_vm_catalog(since);
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
pub(in crate::runtime) fn error(message: &str) -> EvalError {
    EvalError::VmError(message.to_owned())
}

#[cfg(any(test, feature = "suspension-vm"))]
impl Session {
    #[doc(hidden)]
    pub fn install_vm_cursor_driver(&mut self, driver: reconstruct::library::Driver) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            debug.bindings.installed_driver(routes::DriverKind::Library);
            self.engine.library = Some(driver);
        }
    }
    #[doc(hidden)]
    pub fn install_vm_array_plan(&mut self, plan: reconstruct::ArrayPlan) {
        if let Mode::Vm(debug) = &mut self.engine.mode {
            debug.bindings.installed_driver(routes::DriverKind::Array);
            self.engine.array_plan = Some(plan);
        }
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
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

impl Session {
    #[inline(always)]
    pub(in crate::runtime) fn schedule_vm_monitor_event(
        &mut self,
        event: &super::TraceEvent,
    ) -> bool {
        #[cfg(any(test, feature = "suspension-vm"))]
        {
            self.vm_monitor_event(event)
        }
        #[cfg(not(any(test, feature = "suspension-vm")))]
        {
            let _ = event;
            false
        }
    }
}

#[cfg(not(any(test, feature = "suspension-vm")))]
impl Engine {
    #[inline(always)]
    pub(in crate::runtime) const fn enabled(&self) -> bool {
        false
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
mod profile;

#[cfg(any(test, feature = "suspension-vm"))]
mod cycles;

#[cfg(any(test, feature = "suspension-vm"))]
mod stack;
