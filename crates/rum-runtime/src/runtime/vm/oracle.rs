//! Explicit test adapters for native oracle witnesses. A native return may
//! suspend. An observer compiles its held child on the current machine.
use super::{
    Mode, error,
    scope::{Next, Phase},
};
use crate::runtime::{BuiltinFn, EvalError, RuntimeInputRequest, Session};
use rum_core::{Expr, SharedArgs, Symbol};
type OnInput = fn(&mut Session, &RuntimeInputRequest);

pub(super) struct Observer {
    symbol: Symbol,
    handler: BuiltinFn,
    on_input: Option<OnInput>,
}

impl Session {
    /// Opts an installed integration-test witness into the VM. Passing an
    /// observer declares an identity tail on its single held argument.
    #[doc(hidden)]
    pub fn test_vm_bind_oracle_witness(&mut self, name: &str, on_input: Option<OnInput>) {
        let symbol = Symbol::system(name);
        let handler = self
            .builtin_dispatch_spec_for_symbol(&symbol)
            .and_then(|s| s.handler);
        if let (Mode::Vm(debug), Some(handler)) = (&mut self.engine.mode, handler) {
            debug.observers.push(Observer {
                symbol,
                handler,
                on_input,
            });
        }
    }
    fn vm_observer(&self, name: Symbol) -> Option<&Observer> {
        let Mode::Vm(debug) = &self.engine.mode else {
            return None;
        };
        let handler = self.builtin_dispatch_spec_for_symbol(&name)?.handler?;
        debug
            .observers
            .iter()
            .find(|o| o.symbol == name && std::ptr::fn_addr_eq(o.handler, handler))
    }
    pub(super) fn vm_is_witness(&self, name: Symbol) -> bool {
        self.vm_observer(name).is_some()
    }
    pub(super) fn vm_observe_input(
        &mut self,
        name: Symbol,
        request: &RuntimeInputRequest,
    ) -> Result<(), EvalError> {
        let observe = self
            .vm_observer(name)
            .and_then(|o| o.on_input)
            .ok_or_else(|| error("missing VM input witness"))?;
        observe(self, request);
        Ok(())
    }
    pub(super) fn vm_run_witness(
        &mut self,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Next, EvalError> {
        let witness = self
            .vm_observer(name)
            .ok_or_else(|| error("unregistered VM witness"))?;
        if witness.on_input.is_some() {
            let [child] = args.as_ref() else {
                return Err(error("an input witness takes one held child"));
            };
            return Ok(Next::Eval(child.clone(), Phase::ObserveInput(name)));
        }
        let outcome =
            self.run_builtin_handler(witness.handler, &Expr::system_symbol(name.name()), args);
        if matches!(outcome, Err(EvalError::InputRequired { .. })) {
            // The native handler has already installed its continuation. Check
            // its completed value under the active limits before it enters the
            // machine's operand stack. This widens a populated legacy queue.
            self.insert_evaluation_return();
        } else if let Ok(value) = &outcome {
            self.enforce_active_resource_limits_for_expr(value)?;
        }
        outcome.map(Next::Return)
    }
}
