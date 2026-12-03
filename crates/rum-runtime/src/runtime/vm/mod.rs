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
mod oracle;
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
const FIRST_SCOPE_BINDING: usize = BUILTINS.len() + feedback::FAMILY.len() + prepared::FAMILY.len();
#[cfg(any(test, feature = "suspension-vm"))]
const BINDING_COUNT: usize = FIRST_SCOPE_BINDING
    + scope::FAMILY.len()
    + scope::SUPPORT.len()
    + reconstruct::FAMILY.len()
    + comparison::FAMILY.len()
    + loops::FAMILY.len()
    + lazy::FAMILY.len()
    + lazy::SUPPORT.len()
    + super::builtins_context_loader::vm::FAMILY.len()
    + retirement::FAMILY.len()
    + catalog::NATIVE.len()
    + catalog::CURSORS.len();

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
    type Sparse = HashMap<u32, usize, BuildHasherDefault<super::RuntimeCacheHasher>>;
    static INDICES: OnceLock<(Box<[Option<usize>]>, Sparse)> = OnceLock::new();
    if symbol.identity().is_some() {
        return None;
    }
    let (dense, sparse) = INDICES.get_or_init(|| {
        // Host interning before VM installation can place core symbols arbitrarily
        // high. Bound the direct index by catalog size and keep late IDs sparse.
        let mut dense = vec![None; BINDING_COUNT * 8];
        let mut sparse = Sparse::default();
        for (index, &name) in BUILTINS
            .iter()
            .chain(feedback::FAMILY)
            .chain(prepared::FAMILY)
            .chain(scope::FAMILY)
            .chain(scope::SUPPORT)
            .chain(reconstruct::FAMILY)
            .chain(comparison::FAMILY)
            .chain(loops::FAMILY)
            .chain(lazy::FAMILY)
            .chain(lazy::SUPPORT)
            .chain(super::builtins_context_loader::vm::FAMILY)
            .chain(retirement::FAMILY)
            .chain(catalog::NATIVE)
            .chain(catalog::CURSORS)
            .enumerate()
        {
            let id = Symbol::system(name).interned_id();
            if let Some(slot) = dense.get_mut(id as usize) {
                *slot = Some(index);
            } else {
                sparse.insert(id, index);
            }
        }
        (dense.into_boxed_slice(), sparse)
    });
    let id = symbol.interned_id();
    match dense.get(id as usize) {
        Some(slot) => *slot,
        None => sparse.get(&id).copied(),
    }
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
        bindings: [Binding::Core; BINDING_COUNT],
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
pub(in crate::runtime) fn error(message: &str) -> EvalError {
    EvalError::VmError(message.to_owned())
}

#[cfg(any(test, feature = "suspension-vm"))]
impl Session {
    #[doc(hidden)]
    pub fn install_vm_cursor_driver(&mut self, driver: reconstruct::library::Driver) {
        if self.engine.enabled() {
            self.engine.library = Some(driver);
        }
    }
    #[doc(hidden)]
    pub fn install_vm_array_plan(&mut self, plan: reconstruct::ArrayPlan) {
        if self.engine.enabled() {
            self.engine.array_plan = Some(plan);
        }
    }
}

#[cfg(any(test, feature = "suspension-vm"))]
impl Session {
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
