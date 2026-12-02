//! Opt-in bytecode evaluator for the admitted stage-B language subset.
#![forbid(unsafe_code)]

use super::{BuiltinSpec, EvalError, Expr, Session, Symbol};

pub(super) mod bytecode;
mod dispatch;
pub(super) mod frames;
pub(super) mod machine;
mod trace;

const BUILTINS: [&str; 6] = [
    "CompoundExpression",
    "Map",
    "Scan",
    "Plus",
    "SetDelayed",
    "InputString",
];

enum Mode {
    Walker,
    #[cfg(any(test, feature = "suspension-vm"))]
    Vm,
}

#[derive(Clone, Copy)]
enum Binding {
    Core,
    #[cfg(any(test, feature = "suspension-vm"))]
    Replaced,
}

/// Only construction selects the mode. Replacing one of the six registered
/// handlers withdraws that instruction until the stdlib installs its core again.
pub(in crate::runtime) struct Engine {
    mode: Mode,
    bindings: [Binding; 6],
}

#[cfg(not(any(test, feature = "suspension-vm")))]
const _: () = assert!(std::mem::size_of::<Engine>() == 0);

impl Engine {
    pub(super) const WALKER: Self = Self {
        mode: Mode::Walker,
        bindings: [Binding::Core; BUILTINS.len()],
    };

    #[inline(always)]
    fn enabled(&self) -> bool {
        match self.mode {
            Mode::Walker => false,
            #[cfg(any(test, feature = "suspension-vm"))]
            Mode::Vm => true,
        }
    }

    #[inline]
    pub(super) fn registering_builtin(&mut self, spec: &BuiltinSpec) -> Symbol {
        #[cfg(any(test, feature = "suspension-vm"))]
        if matches!(self.mode, Mode::Vm) && spec.handler.is_some() {
            if let Some(index) = BUILTINS.iter().position(|&name| name == spec.name) {
                self.bindings[index] = Binding::Replaced;
            }
        }
        Symbol::system(spec.name)
    }

    fn supports(&self, name: &str) -> bool {
        BUILTINS
            .iter()
            .zip(&self.bindings)
            .any(|(&builtin, binding)| builtin == name && matches!(binding, Binding::Core))
    }
}

impl Session {
    #[inline(always)]
    pub(super) fn evaluate_selected_root(&mut self, expr: Expr) -> Result<Expr, EvalError> {
        if self.engine.enabled() {
            let _entry = super::native_stack_guard::NativeStackEntry::enter();
            return machine::evaluate(self, expr);
        }
        self.evaluate_at_root(expr)
    }

    /// Constructs a session pinned to the experimental bytecode evaluator.
    #[doc(hidden)]
    #[cfg(any(test, feature = "suspension-vm"))]
    pub fn new_suspension_vm() -> Self {
        let mut session = Self::new();
        session.engine.mode = Mode::Vm;
        session
    }

    /// The stdlib installer calls this after registering its canonical handlers.
    #[doc(hidden)]
    #[inline]
    pub fn bind_core_vm_builtins(&mut self) {
        self.engine.bindings = [Binding::Core; BUILTINS.len()];
    }
}

fn error(message: &str) -> EvalError {
    EvalError::VmError(message.to_owned())
}
