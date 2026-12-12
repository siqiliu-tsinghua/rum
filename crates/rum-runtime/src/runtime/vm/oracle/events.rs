//! Listening grants no route. Compilation/park/retirement are read-only
//! observations. Issue hooks may re-enter; never hold a registry borrow
//! across such a call, and check the issuer again before executing its tail.
use super::*;
use crate::runtime::suspension::AbandonReason;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

#[derive(Clone, Copy, Debug)]
pub(in crate::runtime) enum Event<'a> {
    Compiled(&'a Expr),
    Entered,
    Callback,
    NativeHandler,
    /// One actual call into an installed cursor/feedback driver. A drive
    /// which returns Continue or Done is *not* a guest callback entry.
    DriverCallback,
    ChildIssue(&'a Expr),
    ForbiddenNative,
    Armed(&'a RuntimeInputRequest),
    /// A ValueQ/monitor sink consumes this actual child wait internally;
    /// it never offers the host a machine wake slot.
    RetiringInput(&'a RuntimeInputRequest, AbandonReason),
    Retired(AbandonReason),
}

#[derive(Clone, Copy)]
pub(in crate::runtime) struct Hooks {
    pub inspect: fn(&Session, Symbol, Event<'_>),
    pub issue: Option<fn(&mut Session, Symbol, Event<'_>)>,
}

impl Session {
    pub(in crate::runtime) fn with_vm_events<T>(
        &mut self,
        symbol: Symbol,
        hooks: Hooks,
        run: impl FnOnce(&mut Session) -> T,
    ) -> T {
        let key = self
            .vm_watch(symbol, Adapter::Events(hooks))
            .expect("observer requires an installed VM binding");
        let outcome = catch_unwind(AssertUnwindSafe(|| run(self)));
        if let Mode::Vm(debug) = &mut self.engine.mode {
            // A nested subscription shadows this one; a registration removes
            // *all* old keys. Never resurrect an invalidated generation.
            debug.observers.retain(|o| o.key != key);
        }
        outcome.unwrap_or_else(|panic| resume_unwind(panic))
    }
    pub(in crate::runtime::vm) fn vm_event_key(&self, symbol: Symbol) -> Option<Key> {
        let Mode::Vm(debug) = &self.engine.mode else {
            return None;
        };
        debug
            .observers
            .iter()
            .rev()
            .find(|o| o.is_for(symbol) && matches!(o.adapter, Adapter::Events(_)) && o.live(self))
            .map(|o| o.key)
    }
    fn vm_hooks(&self, key: Key) -> Option<Hooks> {
        if self.vm_event_key(key.symbol) != Some(key) {
            return None;
        }
        match self.vm_observer(key)?.adapter {
            Adapter::Events(hooks) => Some(hooks),
            _ => None,
        }
    }
    pub(in crate::runtime::vm) fn vm_body_compiled(
        &self,
        name: Symbol,
        expr: &Expr,
    ) -> Option<Key> {
        let key = self.vm_event_key(name)?;
        self.vm_compiled_key(key, expr)
    }
    pub(in crate::runtime::vm) fn vm_compiled_key(&self, key: Key, expr: &Expr) -> Option<Key> {
        (self.vm_hooks(key)?.inspect)(self, key.symbol, Event::Compiled(expr));
        Some(key)
    }
    pub(in crate::runtime::vm) fn vm_hosted_entry(
        &mut self,
        scope: &crate::runtime::vm::scope::Scope,
    ) -> Result<bool, EvalError> {
        let key = match &scope.phase {
            Phase::Iterator(iter) if iter.awaiting_body() => {
                self.vm_event_key(iter.observation_head())
            }
            Phase::ObservedFunction(key) if self.vm_hooks(*key).is_some() => Some(*key),
            _ => None,
        };
        if let Some(key) = key {
            self.vm_issue_key(key, Event::Entered)?;
        }
        Ok(key.is_some())
    }
    pub(in crate::runtime::vm) fn vm_code_entry(
        &mut self,
        code: &crate::runtime::vm::frames::Code,
        parents: &[crate::runtime::vm::frames::Frame],
        blocks: &[crate::runtime::vm::bytecode::Block],
    ) -> Result<(), EvalError> {
        let block = &blocks[code.block];
        if let Some(key) = block.body_listener.filter(|_| !code.entry_noted) {
            for event in block
                .callback_body
                .then_some(Event::Callback)
                .into_iter()
                .chain([Event::Entered])
            {
                self.vm_issue_key(key, event)?;
                crate::runtime::vm::machine::Machine::check_waiting(parents, blocks, self)?;
                block.check_issue(self, code.pc)?;
            }
        }
        Ok(())
    }
    pub(in crate::runtime) fn vm_issue_event(
        &mut self,
        name: Symbol,
        event: Event<'_>,
    ) -> Result<(), EvalError> {
        if let Some(key) = self.vm_event_key(name) {
            self.vm_issue_key(key, event)?;
        }
        Ok(())
    }
    pub(in crate::runtime::vm) fn vm_issue_key(
        &mut self,
        key: Key,
        event: Event<'_>,
    ) -> Result<(), EvalError> {
        if let Some(hooks) = self.vm_hooks(key) {
            let route = crate::runtime::vm::routes::descriptor(&key.symbol);
            let generation = route.map(|d| self.engine.head_generation(d));
            (hooks.inspect)(self, key.symbol, event);
            if let Some(issue) = hooks.issue {
                issue(self, key.symbol, event);
            }
            self.poll_vm_wake()?;
            let Some(w) = self.vm_observer(key) else {
                return Err(error("binding changed during VM observer callback"));
            };
            if generation != route.map(|d| self.engine.head_generation(d))
                || !self.capability_policy().allows(w.spec.capability)
                || self
                    .definitions
                    .get(&key.symbol)
                    .is_some_and(|d| !d.is_empty())
            {
                return Err(error("VM admission changed during callback"));
            }
        }
        Ok(())
    }
    pub(super) fn vm_note_input(
        &self,
        key: Key,
        request: &RuntimeInputRequest,
        discard: Option<AbandonReason>,
    ) {
        if let Some(hooks) = self.vm_hooks(key) {
            let event = discard.map_or(Event::Armed(request), |r| Event::RetiringInput(request, r));
            (hooks.inspect)(self, key.symbol, event);
        }
    }
    pub(in crate::runtime) fn vm_note_retirement(&self, key: Key, reason: AbandonReason) {
        if let Some(hooks) = self.vm_hooks(key) {
            (hooks.inspect)(self, key.symbol, Event::Retired(reason));
        }
    }
    pub(in crate::runtime) fn vm_forbidden_native(&mut self, head: &Expr, label: &str) -> ! {
        if let Some(name) = crate::runtime::expr_as_symbol(head) {
            self.vm_issue_event(*name, Event::ForbiddenNative)
                .expect("forbidden-native observer");
        }
        panic!("{label}")
    }
}
