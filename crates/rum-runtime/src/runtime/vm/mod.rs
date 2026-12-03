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
mod guest;
#[cfg(any(test, feature = "suspension-vm"))]
pub(super) mod machine;
#[cfg(any(test, feature = "suspension-vm"))]
mod pause;
#[cfg(any(test, feature = "suspension-vm"))]
pub mod prepared;
#[cfg(any(test, feature = "suspension-vm"))]
mod resources;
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
    "Switch",
    "Print",
    "Times",
    "Equal",
    "Less",
    "Min",
    "IntegerQ",
    "OddQ",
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
    "Part",
    "Identity",
];

#[cfg(any(test, feature = "suspension-vm"))]
const BINDING_COUNT: usize = BUILTINS.len()
    + feedback::FAMILY.len()
    + prepared::FAMILY.len()
    + scope::FAMILY.len()
    + scope::SUPPORT.len();

#[cfg(any(test, feature = "suspension-vm"))]
enum Mode {
    Walker,
    Vm(pause::DebugControl),
}

#[cfg(any(test, feature = "suspension-vm"))]
#[derive(Clone, Copy)]
enum Binding {
    Core,
    Replaced,
}

#[cfg(any(test, feature = "suspension-vm"))]
fn binding_index(symbol: &Symbol) -> Option<usize> {
    use std::{collections::HashMap, hash::BuildHasherDefault, sync::OnceLock};
    type Indices = HashMap<Symbol, usize, BuildHasherDefault<super::RuntimeCacheHasher>>;
    static INDICES: OnceLock<Indices> = OnceLock::new();
    INDICES
        .get_or_init(|| {
            BUILTINS
                .iter()
                .chain(feedback::FAMILY)
                .chain(prepared::FAMILY)
                .chain(scope::FAMILY)
                .chain(scope::SUPPORT)
                .enumerate()
                .map(|(i, &name)| (Symbol::system(name), i))
                .collect()
        })
        .get(symbol)
        .copied()
}

/// Only construction selects the mode. Replacing one of the registered
/// handlers withdraws that instruction until the stdlib installs its core again.
pub(in crate::runtime) struct Engine {
    #[cfg(any(test, feature = "suspension-vm"))]
    mode: Mode,
    #[cfg(any(test, feature = "suspension-vm"))]
    bindings: [Binding; BINDING_COUNT],
    #[cfg(any(test, feature = "suspension-vm"))]
    feedback: Option<feedback::Driver>,
    #[cfg(any(test, feature = "suspension-vm"))]
    association: Option<prepared::AssociationDriver>,
}

#[cfg(not(any(test, feature = "suspension-vm")))]
const _: () = assert!(std::mem::size_of::<Engine>() == 0);

impl Engine {
    pub(super) const WALKER: Self = Self {
        #[cfg(any(test, feature = "suspension-vm"))]
        mode: Mode::Walker,
        #[cfg(any(test, feature = "suspension-vm"))]
        bindings: [Binding::Core; BINDING_COUNT],
        #[cfg(any(test, feature = "suspension-vm"))]
        feedback: None,
        #[cfg(any(test, feature = "suspension-vm"))]
        association: None,
    };

    #[cfg(any(test, feature = "suspension-vm"))]
    #[inline(always)]
    pub(in crate::runtime) fn enabled(&self) -> bool {
        match self.mode {
            Mode::Walker => false,
            Mode::Vm(_) => true,
        }
    }

    #[inline]
    pub(super) fn registering_builtin(&mut self, spec: &BuiltinSpec) -> Symbol {
        #[cfg(any(test, feature = "suspension-vm"))]
        if matches!(self.mode, Mode::Vm(_)) && spec.handler.is_some() {
            if let Some(index) = binding_index(&Symbol::system(spec.name)) {
                self.bindings[index] = Binding::Replaced;
            }
        }
        Symbol::system(spec.name)
    }

    #[cfg(any(test, feature = "suspension-vm"))]
    fn supports(&self, symbol: &Symbol) -> bool {
        binding_index(symbol).is_some_and(|i| matches!(self.bindings[i], Binding::Core))
    }
}

impl Session {
    /// Constructs a session pinned to the experimental bytecode evaluator.
    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn new_suspension_vm() -> Self {
        let mut session = Self::new();
        session.engine.mode = Mode::Vm(pause::DebugControl::default());
        session
    }

    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn install_vm_feedback_driver(&mut self, driver: feedback::Driver) {
        if self.engine.enabled() {
            self.engine.feedback = Some(driver);
        }
    }

    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn install_vm_association_driver(&mut self, driver: prepared::AssociationDriver) {
        if self.engine.enabled() {
            self.engine.association = Some(driver);
        }
    }

    /// The stdlib installer calls this after registering its canonical handlers.
    #[doc(hidden)]
    #[inline]
    pub fn bind_core_vm_builtins(&mut self) {
        #[cfg(any(test, feature = "suspension-vm"))]
        {
            self.engine.bindings = [Binding::Core; BINDING_COUNT];
        }
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
fn error(message: &str) -> EvalError {
    EvalError::VmError(message.to_owned())
}
