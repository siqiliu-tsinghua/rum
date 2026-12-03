//! The host input boundary owns one machine. Normal returns, calls and
//! traversal callbacks run in a loop over the machine's two stacks.
use std::sync::Mutex;

use super::boundary::BoundaryFrame;
use super::bytecode::{Instruction, Program, Traversal};
use super::dispatch::{admitted, callee, dispatch, require_stable_symbol};
use super::error;
use super::feedback::Step;
use super::frames::{Code, Each, Frame};
use super::resources::{ParkedMachine, poll_interrupt};
use super::trace::{TraversalTrace, at_path, pass};
use crate::runtime::arithmetic::parts::total_tail;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    EvalError, Session, expr_as_symbol, is_system_symbol_name, system_expr, truthiness_symbol,
};
use rum_core::{Atom, Expr, Symbol};

pub(in crate::runtime) fn evaluate(session: &mut Session, expr: Expr) -> Result<Expr, EvalError> {
    poll_interrupt(session)?;
    let machine = Machine::new(session, expr)?;
    machine.drive(session)
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Machine {
    pub(in crate::runtime) program: Program,
    pub(in crate::runtime) frames: Vec<Frame>,
    pub(in crate::runtime) values: Vec<Expr>,
    pub(super) cleanup: Option<Expr>,
    pub(super) scopes: Vec<(Symbol, crate::runtime::BlockSymbolState, usize)>,
}

impl Machine {
    pub(in crate::runtime) fn new(session: &Session, expr: Expr) -> Result<Self, EvalError> {
        let program = Program::compile(session, &expr)?;
        let root = Code::new(
            program.entry,
            0,
            Vec::new(),
            program.tracing.then_some(expr),
        );
        Ok(Self {
            program,
            frames: vec![Frame::Code(root)],
            values: Vec::new(),
            cleanup: None,
            scopes: Vec::new(),
        })
    }

    pub(super) fn drive(mut self, session: &mut Session) -> Result<Expr, EvalError> {
        let outcome = self.run_until_input(session);
        if matches!(outcome, Err(crate::suspended_request_error!(EvalError))) {
            let input = matches!(outcome, Err(EvalError::InputRequired { .. }));
            session.engine.parked(input);
            if !input {
                session.begin_vm_pause();
            }
            crate::resume_or_suspend!(insert session, BoundaryFrame { machine: Mutex::new(Some(ParkedMachine(self))), input });
            return outcome;
        }
        session.engine.resume_step(false);
        if outcome.is_err() {
            self.unwind(session)?;
        }
        outcome
    }

    pub(super) fn unwind(&mut self, session: &mut Session) -> Result<(), EvalError> {
        while let Some((name, saved, depth)) = self.scopes.pop() {
            session.abandon_single_block_scope(name, saved, depth);
        }
        if let Some(cleanup) = self.cleanup.take() {
            evaluate(session, cleanup)?;
        }
        Ok(())
    }

    pub(in crate::runtime) fn run_until_input(
        &mut self,
        session: &mut Session,
    ) -> Result<Expr, EvalError> {
        let active = session.engine.active_bytes();
        let result = self.run(session, active);
        session.set_vm_active_bytes(active);
        result
    }

    fn run(&mut self, session: &mut Session, active: usize) -> Result<Expr, EvalError> {
        if session.has_up_value_definitions && !super::guest::supported_upvalues(session) {
            return Err(error("unsupported session upvalues"));
        }
        while !self.frames.is_empty() {
            poll_interrupt(session)?;
            self.check_stack(session)?;
            if session.current_memory_limit.is_some() {
                self.charge_active(session, active)?;
            }
            let frame = self
                .frames
                .last_mut()
                .ok_or_else(|| error("missing current frame"))?;
            let code = match frame {
                Frame::Each(each) => {
                    if let Some(code) =
                        each.advance(session, &mut self.values, &mut self.program)?
                    {
                        self.frames.push(Frame::Code(code));
                    } else {
                        self.frames.pop();
                    }
                    continue;
                }
                Frame::Feedback(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    match f.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            self.push_expression(session, expr, false)?;
                        }
                        Step::Return(value) => {
                            self.frames.pop();
                            self.values.push(value);
                        }
                    }
                    continue;
                }
                Frame::Prepared(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    match f.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => self.push_expression(session, expr, false)?,
                        Step::Return(value) => {
                            let original = f.original.take();
                            self.frames.pop();
                            if let Some(call) = original {
                                self.finish_prepared_call(session, &call, value)?;
                            } else {
                                self.values.push(value);
                            }
                        }
                    }
                    continue;
                }
                Frame::Code(code) => code,
            };
            let block = &self.program.blocks[code.block];
            let Some(instruction) = block.get(code.pc) else {
                if self.values.len().checked_sub(code.base) != Some(1) {
                    return Err(error("code block must return exactly one value"));
                }
                if let Some(&(entry, blocks, definitions)) = self.program.temporaries.last() {
                    if entry == code.block {
                        self.program.temporaries.pop();
                        self.program.blocks.truncate(blocks);
                        self.program.definitions.truncate(definitions);
                    }
                }
                self.frames.pop();
                continue;
            };
            if session.engine.pause_before_instruction() {
                return Err(EvalError::VmPaused);
            }
            code.pc += 1;
            match instruction {
                Instruction::Guest(super::guest::Op::FinishCall(_))
                    if !self.program.tracing
                        && self.values.len() > code.base
                        && matches!(
                            self.values.last(),
                            Some(Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                        ) => {}
                Instruction::Guest(op) => {
                    let op = op.clone();
                    self.execute_guest(session, op)?;
                }
                Instruction::Push(value) => {
                    if let Some(name) = expr_as_symbol(value) {
                        if session.symbol_is_atom_evaluation_stable(name) {
                            self.values.push(value.clone());
                            continue;
                        }
                        if let Some(body) = super::guest::own_value(session, *name)? {
                            if &body != value {
                                if self.program.tracing {
                                    pass(session, value, &body);
                                }
                                self.push_expression(session, body, false)?;
                                continue;
                            }
                        } else {
                            require_stable_symbol(session, name)?;
                        }
                    }
                    self.values.push(value.clone());
                }
                Instruction::Local(slot) => {
                    let value = code
                        .locals
                        .get(*slot)
                        .ok_or_else(|| error("unbound lexical slot"))?;
                    self.values.push(value.clone());
                }
                Instruction::Discard => {
                    pop(&mut self.values, code.base)?;
                }
                Instruction::List(n, splice) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    let args = if *splice {
                        super::guest::list_arguments(args)
                    } else {
                        args
                    };
                    self.values.push(Expr::call(system_expr("List"), args));
                }
                Instruction::Plus(n) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    if session.has_up_value_definitions {
                        if let Some(rhs) = super::guest::arithmetic_rule(session, "Plus", &args)? {
                            self.push_expression(session, rhs, false)?;
                            continue;
                        }
                        // Plus[x] is also the single-term reduction of a contraction.
                        if let [term] = args.as_slice() {
                            if let Err(denied) = admitted(session, "Plus")? {
                                self.values.push(denied);
                            } else {
                                self.values.push(term.clone());
                            }
                            continue;
                        }
                    }
                    if !args
                        .iter()
                        .all(|arg| matches!(arg, Expr::Atom(Atom::Integer(_) | Atom::Rational(_))))
                    {
                        return Err(error("Plus requires integer operands"));
                    }
                    self.values.push(dispatch(session, "Plus", args.into())?);
                }
                Instruction::Define(id) => {
                    let def = &self.program.definitions[*id];
                    let op = Symbol::system("SetDelayed");
                    let stable_head = matches!(&def.lhs, Expr::Call { head, .. }
                        if expr_as_symbol(head).is_some_and(|name| session.symbol_is_atom_evaluation_stable(name)
                            && session.attribute_set_for_symbol(name).is_empty()));
                    if stable_head {
                        let value = match admitted(session, op.name())? {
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
                        self.frames.push(Frame::Prepared(Box::new(
                            super::prepared::Prepared::new(session, op, args, self.values.len()),
                        )));
                    }
                }
                Instruction::ArmCleanup(template) => {
                    if self.cleanup.is_some() || !self.scopes.is_empty() {
                        return Err(error("nested cleanup scopes are outside the VM probe"));
                    }
                    let cleanup = template.instantiate(&code.locals);
                    // The probe admits a synchronous store. More general cleanup
                    // bodies require their own unwind and re-suspension phases.
                    let Some([lhs, _]) =
                        crate::runtime::call_items_with_head(&cleanup, &system_expr("SetDelayed"))
                    else {
                        return Err(error(
                            "the WithCleanup probe requires a synchronous SetDelayed cleanup",
                        ));
                    };
                    super::bytecode::unary_pattern(lhs)?;
                    self.cleanup = Some(cleanup);
                }
                Instruction::DisarmCleanup => {
                    self.cleanup.take();
                }
                Instruction::Call(name) => {
                    let arg = pop(&mut self.values, code.base)?;
                    let name = *name;
                    if matches!(&arg,Expr::Call { head,.. } if is_system_symbol_name(head,"Sequence"))
                    {
                        let args = super::guest::user_arguments(vec![arg]);
                        if let Some(body) = super::guest::user_rule(session, name, &args)? {
                            self.push_expression(session, body, false)?;
                        } else {
                            self.values.push(Expr::call_with_shared_args(
                                Expr::Atom(Atom::Symbol(name)),
                                args,
                            ));
                        }
                        continue;
                    }
                    if let Some(callee) =
                        callee(session, &mut self.program, name, &arg, self.values.len())?
                    {
                        self.frames.push(Frame::Code(callee));
                    } else {
                        self.values
                            .push(Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg]));
                    }
                }
                Instruction::Each(mode, body, path) => {
                    let name = match mode {
                        Traversal::Map => "Map",
                        Traversal::Scan => "Scan",
                        Traversal::Fold => "Fold",
                    };
                    let list = pop(&mut self.values, code.base)?;
                    if let Err(denied) = admitted(session, name)? {
                        if *mode == Traversal::Fold {
                            pop(&mut self.values, code.base)?;
                        }
                        if let Some(source) = &code.trace_source {
                            pass(session, at_path(source, path)?, &denied);
                        }
                        self.values.push(denied);
                        continue;
                    }
                    let Expr::Call { head, args } = list else {
                        return Err(error("traversal requires a List"));
                    };
                    if !is_system_symbol_name(&head, "List") {
                        return Err(error("traversal requires a List"));
                    }
                    let trace = match &code.trace_source {
                        Some(source) => Some(TraversalTrace::start(
                            session,
                            *mode,
                            at_path(source, path)?,
                            &args,
                        )?),
                        None => None,
                    };
                    let base = self
                        .values
                        .len()
                        .checked_sub(usize::from(*mode == Traversal::Fold))
                        .ok_or_else(|| error("missing Fold seed"))?;
                    let each = Each::new(*mode, *body, args, base, code.locals.clone(), trace);
                    self.frames.push(Frame::Each(each));
                }
                Instruction::InputString(n) => {
                    poll_interrupt(session)?;
                    let args = take(&mut self.values, code.base, *n)?;
                    self.values
                        .push(dispatch(session, "InputString", args.into())?);
                }
                Instruction::Guard(name, end) => {
                    if let Err(denied) = admitted(session, name.name())? {
                        if name.is_system_name("If") {
                            pop(&mut self.values, code.base)?;
                        }
                        self.values.push(denied);
                        code.pc = *end;
                    }
                }
                Instruction::Jump(dest) => code.pc = *dest,
                Instruction::Branch(branch) => {
                    let condition = pop(&mut self.values, code.base)?;
                    match truthiness_symbol(&condition) {
                        Some(true) => (),
                        Some(false) => code.pc = branch.when_false,
                        None => {
                            self.values.push(condition);
                            code.pc = branch.when_unknown;
                        }
                    }
                }
                Instruction::Residual(held, index, end) => {
                    code.pc = *end;
                    let condition = pop(&mut self.values, code.base)?;
                    let source = held.instantiate(&code.locals);
                    let Expr::Call { head, args } = &source else {
                        return Err(error("invalid held conditional"));
                    };
                    if args[*index] == condition {
                        self.values.push(source);
                    } else {
                        let mut args = args.to_vec();
                        args[*index] = condition;
                        let residual = Expr::call(head.as_ref().clone(), args);
                        if self.program.tracing {
                            pass(session, &source, &residual);
                            code.pc += 1; // the residual's next pass has its own trace
                        }
                        self.push_expression(session, residual, true)?;
                    }
                }
                Instruction::EvaluateHeld(held, top) => {
                    let expr = held.instantiate(&code.locals);
                    let top = *top;
                    self.push_expression(session, expr, top)?;
                }
                Instruction::InvalidConditional(name, held) => {
                    let source = held.instantiate(&code.locals);
                    let Expr::Call { args, .. } = &source else {
                        return Err(error("invalid conditional diagnostic source"));
                    };
                    let mut args = args.to_vec();
                    if name.is_system_name("If") && !args.is_empty() {
                        args[0] = pop(&mut self.values, code.base)?;
                    }
                    // These arities only publish the canonical diagnostic. The
                    // native handler never visits a held operand on this path.
                    let value = dispatch(session, name.name(), args.into())?;
                    if value != source
                        && matches!(&value, Expr::Call { head, .. } if is_system_symbol_name(head, name.name()))
                    {
                        if self.program.tracing {
                            pass(session, &source, &value);
                            code.pc += 1;
                        }
                        self.push_expression(session, value, true)?;
                    } else {
                        self.values.push(value);
                    }
                }
                Instruction::LogicOperand(logic, index, end) => {
                    let value = self
                        .values
                        .last()
                        .ok_or_else(|| error("missing logical operand"))?;
                    if let Some(answer) = logic.short_circuit(value) {
                        take(&mut self.values, code.base, index + 1)?;
                        self.values.push(answer);
                        code.pc = *end;
                    }
                }
                Instruction::LogicResult(logic, count) => {
                    let operands = take(&mut self.values, code.base, *count)?;
                    self.values.push(logic.finish(operands));
                }
                Instruction::Total(count) => {
                    let args = take(&mut self.values, code.base, *count)?;
                    if let Err(denied) = admitted(session, "Total")? {
                        self.values.push(denied);
                    } else if let Some(tail) = total_tail(&args) {
                        self.push_expression(session, tail, true)?;
                    } else {
                        self.values.push(Expr::call(system_expr("Total"), args));
                    }
                }
                Instruction::Reject(message) => return Err(EvalError::VmError(message.clone())),
                Instruction::TracePass(path) => {
                    let source = code
                        .trace_source
                        .as_ref()
                        .ok_or_else(|| error("missing trace source"))?;
                    let value = self
                        .values
                        .last()
                        .ok_or_else(|| error("missing trace result"))?;
                    pass(session, at_path(source, path)?, value);
                }
            }
        }
        pop(&mut self.values, 0)
    }
}

pub(super) fn pop(values: &mut Vec<Expr>, base: usize) -> Result<Expr, EvalError> {
    if values.len() <= base {
        return Err(error("missing operand"));
    }
    values.pop().ok_or_else(|| error("missing operand"))
}

pub(super) fn take(
    values: &mut Vec<Expr>,
    base: usize,
    count: usize,
) -> Result<Vec<Expr>, EvalError> {
    let start = values
        .len()
        .checked_sub(count)
        .filter(|start| *start >= base)
        .ok_or_else(|| error("missing operands"))?;
    Ok(values.split_off(start))
}
