//! Conditional loop phases resume through the same scope return and unwind path.
use super::scope::{Next, Phase};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::kernel_data::control_data::vm_iteration;
use crate::runtime::{EvalError, Session, is_system_symbol_name, system_expr};
use rum_core::{Expr, SharedArgs, Symbol};

pub const FAMILY: &[&str] = &["Do", "For", "Product", "Sum", "Table", "Until", "While"];
pub type Preflight = fn(&Session, &[Expr], bool, bool) -> Result<(), EvalError>;

impl Session {
    #[doc(hidden)]
    pub fn install_vm_iterator_preflight(&mut self, check: Preflight) {
        if let super::Mode::Vm(debug) = &mut self.engine.mode {
            debug
                .bindings
                .installed_driver(super::routes::DriverKind::Iterator);
            self.engine.iterator_preflight = Some(check);
        }
    }
}

#[derive(rum_derive::FrameRootTrace)]
enum Slot {
    ForInit,
    ForTest,
    ForBody,
    ForIncrement,
    WhileTest,
    WhileBody,
    UntilBody,
    UntilTest,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct ConditionalLoop {
    args: SharedArgs,
    slot: Slot,
}

pub(super) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> Result<Next, EvalError> {
    let (min, max, slot) = match name.name() {
        "For" => (3, 4, Slot::ForInit),
        "While" => (1, 2, Slot::WhileTest),
        "Until" => (1, 2, Slot::UntilBody),
        _ => {
            // The stdlib adds a static product check before any bounds
            // run. A kernel-only ControlData delegate has no such hook.
            // Iteration still checks the cumulative product at each bound.
            if let Some(check) = s.engine.iterator_preflight.filter(|_| args.len() > 2) {
                #[cfg(test)]
                s.vm_issue_event(name, super::oracle::Event::DriverCallback)?;
                check(
                    s,
                    &args,
                    matches!(name.name(), "Table" | "Do"),
                    name.is_system_name("Table"),
                )?;
            }
            return vm_iteration::Iteration::start(s, name, args);
        }
    };
    if !(min..=max).contains(&args.len()) {
        return Ok(Next::Return(s.invalid_call_with_arg_range(
            name.name(),
            &args,
            min,
            max,
        )));
    }
    Ok(ConditionalLoop { args, slot }.evaluate())
}

impl ConditionalLoop {
    fn evaluate(self) -> Next {
        let index = match self.slot {
            Slot::ForInit | Slot::WhileTest | Slot::UntilTest => 0,
            Slot::ForTest | Slot::WhileBody | Slot::UntilBody => 1,
            Slot::ForIncrement => 2,
            Slot::ForBody => 3,
        };
        let child = self
            .args
            .get(index)
            .cloned()
            .unwrap_or_else(|| system_expr("Null"));
        Next::Eval(child, Phase::Loop(self))
    }

    pub(super) fn resume(mut self, result: Result<Expr, EvalError>) -> Result<Next, EvalError> {
        self.slot = match self.slot {
            Slot::ForInit | Slot::ForIncrement => {
                result?;
                Slot::ForTest
            }
            Slot::ForTest | Slot::WhileTest | Slot::UntilTest => {
                let truth = is_system_symbol_name(&result?, "True");
                match self.slot {
                    Slot::ForTest if truth => Slot::ForBody,
                    Slot::WhileTest if truth => Slot::WhileBody,
                    Slot::UntilTest if !truth => Slot::UntilBody,
                    _ => return Ok(Next::Return(system_expr("Null"))),
                }
            }
            Slot::ForBody | Slot::WhileBody | Slot::UntilBody => match result {
                Ok(_) | Err(EvalError::Continue) => match self.slot {
                    Slot::ForBody => Slot::ForIncrement,
                    Slot::WhileBody => Slot::WhileTest,
                    _ => Slot::UntilTest,
                },
                Err(EvalError::Break) => return Ok(Next::Return(system_expr("Null"))),
                Err(error) => return Err(error),
            },
        };
        Ok(self.evaluate())
    }
}

impl ConditionalLoop {
    pub(super) fn profile_child(&self) -> Option<crate::runtime::profiling::logical::PhaseKey> {
        use crate::runtime::profiling::logical::PhaseKey;
        match self.slot {
            Slot::WhileTest => Some(PhaseKey::WhileTestEvaluate),
            Slot::WhileBody => Some(PhaseKey::WhileBodyEvaluate),
            _ => None,
        }
    }
}
