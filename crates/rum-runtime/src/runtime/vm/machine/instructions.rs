//! Issuing an opcode updates its frame before any handler can park or raise.
use super::{Machine, pop};
use crate::runtime::vm::bytecode::Traversal;
use crate::runtime::vm::dispatch::{admitted, admitted_symbol, require_inert_tag};
use crate::runtime::vm::frames::{Code, Each, Frame};
use crate::runtime::vm::prepared::Prepared;
use crate::runtime::vm::profile::{End, Turn};
use crate::runtime::vm::resources::{poll_guest, poll_interrupt};
use crate::runtime::vm::trace::{TraversalTrace, at_path, pass};
use crate::runtime::vm::{error, guest};
use crate::runtime::{EvalError, Session, expr_as_symbol, is_system_symbol_name};
use rum_core::{Atom, Expr, Symbol};

impl Code {
    #[inline]
    pub(super) fn issue(&mut self) {
        #[cfg(test)]
        super::probe::record(super::probe::Event::Issue(self.pc));
        self.last_pc = self.pc;
        self.pc += 1;
    }

    #[inline]
    pub(super) fn issue_cold(&mut self, session: &Session, offset: usize) -> Result<(), EvalError> {
        if offset != 0 {
            poll_guest(session)?;
        }
        self.issue();
        Ok(())
    }
}

#[cold]
pub(super) fn operand_fault(session: &Session, offset: usize, message: &str) -> EvalError {
    if offset != 0 {
        if let Err(interrupt) = poll_interrupt(session) {
            return interrupt;
        }
    }
    error(message)
}

impl Machine {
    pub(in crate::runtime::vm) const MAX_SIMPLE_RUN: usize = 1024;

    /// The caller already checked atom stability for the selected symbol.
    pub(in crate::runtime::vm) fn push_unstable_symbol(
        &mut self,
        session: &mut Session,
        name: Symbol,
    ) -> Result<(), EvalError> {
        if session.vm_loads_stub(&name) {
            return self.scope_step(session, Session::vm_autoload(name));
        }
        let value = Expr::Atom(Atom::Symbol(name));
        if let Some(result) = session.vm_context_symbol(name) {
            let result = result?;
            pass(session, &value, &result);
            self.values.push(result);
            return Ok(());
        }
        if let Some(body) = guest::own_value(session, name)? {
            if let Some(guard) = guest::own_guard(session, name, &body, &self.program) {
                return self.start_own_guard(session, guard);
            }
            if body != value {
                return self.push_own_value(session, name, body);
            }
        } else {
            require_inert_tag(session, &name)?;
        }
        self.values.push(value);
        Ok(())
    }

    pub(super) fn define(
        &mut self,
        session: &mut Session,
        id: usize,
        profile: Option<Turn<'_>>,
    ) -> Result<(), EvalError> {
        let def = &self.program.definitions[id];
        let op = Symbol::system("SetDelayed");
        let stable_head = matches!(&def.lhs, Expr::Call { head, .. }
            if expr_as_symbol(head).is_some_and(|name| session.symbol_is_atom_evaluation_stable(name)
                && session.attribute_set_for_symbol(name).is_empty()));
        if stable_head {
            let value = match admitted_symbol(session, op)? {
                Ok(_) => {
                    if let Some(mut turn) = profile {
                        turn.builtin(session, End::Next, op, 2);
                    }
                    session.vm_commit_definition(
                        op,
                        Default::default(),
                        None,
                        def.lhs.clone(),
                        Some(def.rhs.clone()),
                    )?
                }
                Err(denied) => denied,
            };
            self.values.push(value);
        } else {
            let args = vec![def.lhs.clone(), def.rhs.clone()].into();
            self.push_frame(Frame::Prepared(Box::new(Prepared::new(
                session,
                op,
                args,
                self.values.len(),
            ))));
        }
        Ok(())
    }
}

impl Code {
    /// Recover the literal callback of the active Map instruction, not a
    /// test of its spelling after some earlier callback changed a binding.
    /// Neither the source collection nor any completed element runs again.
    pub(in crate::runtime::vm) fn map_function(
        &self,
        block: &crate::runtime::vm::bytecode::Block,
    ) -> Result<Expr, EvalError> {
        use crate::runtime::vm::bytecode::Instruction;
        let Some(Instruction::Each(Traversal::Map, _, path)) = block.get(self.last_pc) else {
            return Err(error("missing Map caller"));
        };
        let source = match &self.trace_source {
            Some(expr) => at_path(expr, path)?,
            None => block
                .sources
                .iter()
                .find(|(_, end, _)| *end == self.pc)
                .map(|(_, _, expr)| expr)
                .or(block.root.as_ref())
                .ok_or_else(|| error("missing Map source"))?,
        };
        let Expr::Call { head, args } = source else {
            return Err(error("invalid Map source"));
        };
        let [function, _] = args.as_ref() else {
            return Err(error("invalid Map arity"));
        };
        if !is_system_symbol_name(head, "Map") {
            return Err(error("invalid Map source"));
        }
        if self.trace_source.is_some() {
            return Ok(function.clone());
        }
        Ok(crate::runtime::vm::control::Held::instantiate_source(
            function,
            &block.parameters,
            &self.locals,
        ))
    }

    pub(super) fn each(
        &self,
        session: &mut Session,
        mode: Traversal,
        body: usize,
        path: &[usize],
        values: &mut Vec<Expr>,
        profile: Option<(Turn<'_>, usize)>,
    ) -> Result<Option<Frame>, EvalError> {
        let name = mode.name();
        let list = pop(values, self.base)?;
        if let Err(denied) = admitted(session, name)? {
            if mode == Traversal::Fold {
                pop(values, self.base)?;
            }
            if let Some(source) = &self.trace_source {
                pass(session, at_path(source, path)?, &denied);
            }
            values.push(denied);
            return Ok(None);
        }
        if let Some((mut turn, arity)) = profile {
            turn.builtin(session, End::Next, Symbol::system(name), arity);
        }
        let Expr::Call { head, args } = list else {
            if mode == Traversal::Scan {
                let result = crate::runtime::system_expr("Null");
                if let Some(source) = &self.trace_source {
                    pass(session, at_path(source, path)?, &result);
                }
                values.push(result);
                return Ok(None);
            }
            return Err(error("traversal requires a List"));
        };
        if !is_system_symbol_name(&head, "List") {
            return Err(error("traversal requires a List"));
        }
        let trace = match &self.trace_source {
            Some(source) => Some(TraversalTrace::start(
                session,
                mode,
                at_path(source, path)?,
                &args,
            )?),
            None => None,
        };
        let base = values
            .len()
            .checked_sub(usize::from(mode == Traversal::Fold))
            .ok_or_else(|| error("missing Fold seed"))?;
        let each = Each::new(mode, body, args, base, self.locals.clone(), trace);
        Ok(Some(Frame::Each(Box::new(each))))
    }
}
