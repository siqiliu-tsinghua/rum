//! Explicit per-installation test adapters. Observing an instruction does not
//! authorize it; a native fixture can only be invoked by its own prepared ABI.
use super::{
    error,
    scope::{Next, Phase},
};
use crate::runtime::{
    AttributeSet, BuiltinSpec, EvalError, RuntimeInputRequest, Session,
    kernel_api::{FrameRootTrace, FrameRootVisitor},
};
#[cfg(test)]
use rum_core::Expr;
use rum_core::{SharedArgs, Symbol};
use std::sync::atomic::{AtomicU64, Ordering};
type OnInput = fn(&mut Session, &RuntimeInputRequest);

#[cfg(test)]
pub(in crate::runtime) mod events;
#[cfg(test)]
pub(in crate::runtime) mod growth;
#[cfg(test)]
pub(in crate::runtime) use events::Event;

#[derive(Clone, Copy, Debug, PartialEq, Eq, FrameRootTrace)]
pub(in crate::runtime) struct Key {
    symbol: Symbol,
    installation: u64,
}

#[derive(Clone, Copy, FrameRootTrace)]
pub(in crate::runtime) struct Waiting {
    witness: Key,
    #[cfg(test)]
    pub(super) listener: Option<Key>,
}

mod input;

#[derive(Clone, Copy)]
enum Adapter {
    Native,
    Input(OnInput),
    #[cfg(test)]
    Tail(fn(&Expr, &SharedArgs) -> std::ops::ControlFlow<Expr, Expr>),
    #[cfg(test)]
    Events(events::Hooks),
}

pub(super) struct Observer {
    key: Key,
    spec: BuiltinSpec,
    bound_at: u64,
    attributes: AttributeSet,
    adapter: Adapter,
}

impl Observer {
    pub(super) fn is_for(&self, symbol: Symbol) -> bool {
        self.key.symbol == symbol
    }
    fn live(&self, s: &Session) -> bool {
        Some(self.spec) == s.builtin_dispatch_spec_for_symbol(&self.key.symbol)
            && self.attributes == s.attribute_set_for_symbol(&self.key.symbol)
    }
}
impl Adapter {
    fn grants_abi(self) -> bool {
        match self {
            #[cfg(test)]
            Adapter::Events(_) => false,
            _ => true,
        }
    }
}

impl Session {
    fn vm_watch(&mut self, symbol: Symbol, adapter: Adapter) -> Option<Key> {
        let spec = self.builtin_dispatch_spec_for_symbol(&symbol)?;
        spec.handler?;
        let attributes = self.attribute_set_for_symbol(&symbol);
        let debug = &mut self.engine.debug;
        // A parked token cannot alias a newer subscription, even on the same
        // function address or in another session. Mint only on explicit opt-in.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let installation = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("VM test subscriptions exhausted");
        let key = Key {
            symbol,
            installation,
        };
        if adapter.grants_abi() {
            debug.bindings.advance();
        }
        let bound_at = debug.bindings.generation;
        debug.observers.push(Observer {
            key,
            spec,
            bound_at,
            attributes,
            adapter,
        });
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::VmExecution);
        Some(key)
    }
    /// A native witness or an identity tail around a single held child. This
    /// existing integration-test API cannot reinstate a withdrawn instruction.
    #[doc(hidden)]
    pub fn test_vm_bind_oracle_witness(&mut self, name: &str, on_input: Option<OnInput>) {
        let symbol = Symbol::system(name);
        if super::routes::descriptor(&symbol).is_none() {
            self.vm_watch(symbol, on_input.map_or(Adapter::Native, Adapter::Input));
        }
    }
    #[cfg(test)]
    pub(in crate::runtime) fn register_vm_test_callback(&mut self, spec: BuiltinSpec) {
        self.register_builtin(spec);
        self.vm_watch(Symbol::system(spec.name), Adapter::Native);
    }
    #[cfg(test)]
    pub(in crate::runtime) fn register_vm_test_tail(
        &mut self,
        spec: BuiltinSpec,
        tail: fn(&Expr, &SharedArgs) -> std::ops::ControlFlow<Expr, Expr>,
    ) {
        self.register_builtin(spec);
        self.vm_watch(Symbol::system(spec.name), Adapter::Tail(tail));
    }
    fn vm_observer(&self, key: Key) -> Option<&Observer> {
        let debug = &self.engine.debug;
        debug
            .observers
            .iter()
            .rev()
            .find(|o| o.key == key && o.live(self))
    }
    fn vm_witness(&self, name: Symbol) -> Option<&Observer> {
        let debug = &self.engine.debug;
        debug
            .observers
            .iter()
            .rev()
            .find(|o| o.is_for(name) && o.adapter.grants_abi() && o.live(self))
    }
    pub(super) fn vm_is_witness(&self, name: Symbol) -> bool {
        self.vm_witness(name).is_some()
    }
    pub(super) fn vm_witness_epoch(&self, name: Symbol) -> Option<u64> {
        self.vm_witness(name).map(|o| o.bound_at)
    }
    pub(super) fn vm_observe_input(
        &mut self,
        key: Key,
        request: &RuntimeInputRequest,
        #[cfg(test)] discard: Option<crate::runtime::suspension::AbandonReason>,
    ) {
        if let Some(Adapter::Input(observe)) = self.vm_observer(key).map(|o| o.adapter) {
            observe(self, request);
        }
        #[cfg(test)]
        self.vm_note_input(key, request, discard);
    }
    pub(super) fn vm_run_witness(
        &mut self,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Next, EvalError> {
        let witness = self
            .vm_witness(name)
            .ok_or_else(|| error("unregistered VM witness"))?;
        #[cfg(test)]
        let head = Expr::system_symbol(name.name());
        match witness.adapter {
            Adapter::Input(_) => {
                let [child] = args.as_ref() else {
                    return Err(error("an input witness takes one held child"));
                };
                let waiting = Waiting {
                    witness: witness.key,
                    #[cfg(test)]
                    listener: self.vm_event_key(name),
                };
                Ok(Next::Eval(child.clone(), Phase::ObserveInput(waiting)))
            }
            #[cfg(test)]
            Adapter::Tail(tail) => {
                self.vm_issue_event(name, Event::Callback)?;
                Ok(match tail(&head, args) {
                    std::ops::ControlFlow::Continue(child) => Next::Eval(child, Phase::Tail),
                    std::ops::ControlFlow::Break(value) => Next::Return(value),
                })
            }
            #[cfg(test)]
            Adapter::Events(_) => Err(error("a VM listener cannot grant a native ABI")),
            Adapter::Native => {
                let handler = witness
                    .spec
                    .handler
                    .ok_or_else(|| error("missing fixture handler"))?;
                let key = witness.key;
                let outcome = self.invoke_vm_handler(handler, name, args);
                if matches!(outcome, Err(EvalError::InputRequired { .. })) {
                    self.insert_checked_value();
                } else if let Ok(value) = &outcome {
                    if self.vm_observer(key).is_none() {
                        return Err(error("fixture binding changed during native callback"));
                    }
                    self.enforce_active_resource_limits_for_expr(value)?;
                }
                outcome.map(Next::Return)
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(feature = "test-continuation-slots")]
pub(in crate::runtime::vm) mod local_reader;

#[cfg(feature = "test-continuation-slots")]
pub(super) type RelationEvent = (&'static str, usize, usize, usize, usize);

#[cfg(feature = "test-continuation-slots")]
impl Session {
    /// Session-local observation of the two drivers at actual reserve sites.
    /// Observer storage is outside the guest's budget. A fresh session ignores
    /// events until this method first enables observation.
    #[doc(hidden)]
    pub fn test_take_relation_events(&mut self) -> Vec<RelationEvent> {
        self.engine
            .debug
            .relation_events
            .replace(Vec::new())
            .unwrap_or_default()
    }

    #[doc(hidden)]
    pub fn test_note_relation(&mut self, site: &'static str, a: usize, b: usize) {
        if self.engine.debug.relation_events.is_some() {
            let s = self.checkpoint_memory_proxy_bytes().unwrap_or_default();
            let r = self.retained_admission_bytes().unwrap_or_default();
            if let Some(events) = &mut self.engine.debug.relation_events {
                events.push((site, a, b, s, r));
            }
        }
    }
}

#[cfg(feature = "test-continuation-slots")]
impl Session {
    #[doc(hidden)]
    pub fn test_relation_working_bytes(&self) -> usize {
        self.engine.debug.native_storage_bytes
    }

    #[doc(hidden)]
    pub fn test_trace_parked_relation(&self, v: &mut dyn FrameRootVisitor) {
        self.pending_suspension
            .as_ref()
            .unwrap()
            .trace_frame_roots(v);
    }
}
