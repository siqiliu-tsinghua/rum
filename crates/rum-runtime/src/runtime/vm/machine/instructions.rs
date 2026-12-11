//! Issuing an opcode updates its frame before any handler can park or raise.
use super::{Machine, pop};
use crate::runtime::vm::bytecode::Traversal;
use crate::runtime::vm::dispatch::{admitted, admitted_symbol, dispatch, require_inert_tag};
use crate::runtime::vm::frames::{Code, Each, Frame};
use crate::runtime::vm::prepared::Prepared;
use crate::runtime::vm::resources::poll_interrupt;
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
            poll_interrupt(session)?;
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
    pub(super) fn push_unstable_symbol(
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
                return self.scope_step(session, guard);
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

    pub(super) fn plus(
        &mut self,
        session: &mut Session,
        name: Symbol,
        args: Vec<Expr>,
    ) -> Result<(), EvalError> {
        if session.has_up_value_definitions {
            if let Some(rhs) = guest::arithmetic_rule(session, "Plus", &args)? {
                self.push_rule_rhs(session, rhs)?;
                return Ok(());
            }
            // Plus[x] is also the single-term reduction of a contraction.
            if let [term] = args.as_slice() {
                if let Err(denied) = admitted_symbol(session, name)? {
                    self.values.push(denied);
                } else {
                    self.values.push(term.clone());
                }
                return Ok(());
            }
        }
        if !args.iter().all(guest::algebraic_term) {
            if args.iter().any(
                |a| matches!(a, Expr::Call { head, .. } if is_system_symbol_name(head, "List")),
            ) {
                self.thread_arithmetic(session, name, args)?;
                return Ok(());
            }
            return Err(error("Plus requires integer operands or symbolic terms"));
        }
        self.values.push(dispatch(session, name, args.into())?);
        Ok(())
    }

    pub(super) fn define(&mut self, session: &mut Session, id: usize) -> Result<(), EvalError> {
        let def = &self.program.definitions[id];
        let op = Symbol::system("SetDelayed");
        let stable_head = matches!(&def.lhs, Expr::Call { head, .. }
            if expr_as_symbol(head).is_some_and(|name| session.symbol_is_atom_evaluation_stable(name)
                && session.attribute_set_for_symbol(name).is_empty()));
        if stable_head {
            let value = match admitted_symbol(session, op)? {
                Ok(_) => session.vm_commit_definition(
                    op,
                    Default::default(),
                    None,
                    def.lhs.clone(),
                    Some(def.rhs.clone()),
                )?,
                Err(denied) => denied,
            };
            self.values.push(value);
        } else {
            let args = vec![def.lhs.clone(), def.rhs.clone()].into();
            self.frames.push(Frame::Prepared(Box::new(Prepared::new(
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
    pub(super) fn each(
        &self,
        session: &mut Session,
        mode: Traversal,
        body: usize,
        path: &[usize],
        values: &mut Vec<Expr>,
    ) -> Result<Option<Frame>, EvalError> {
        let name = match mode {
            Traversal::Map => "Map",
            Traversal::Scan => "Scan",
            Traversal::Fold => "Fold",
        };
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
        let Expr::Call { head, args } = list else {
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
        Ok(Some(Frame::Each(each)))
    }
}
