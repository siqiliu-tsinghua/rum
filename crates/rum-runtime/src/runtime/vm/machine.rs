//! The host input boundary owns one machine. Normal returns, calls and
//! traversal callbacks run in a loop over the machine's two stacks.
use std::sync::{Arc, Mutex};

use super::bytecode::{Instruction, Program, Traversal};
use super::dispatch::{admitted, callee, dispatch, require_stable_symbol};
use super::error;
use super::frames::{Code, Each, Frame};
use super::trace::{TraversalTrace, at_path, pass};
use crate::runtime::kernel_api::{
    AbandonmentContext, FrameAbandon, FrameAbandonAction, FrameAction, FrameRootTrace,
    FrameRootVisitor, SuspensionFrame,
};
use crate::runtime::{EvalError, Session, expr_as_symbol, is_system_symbol_name, system_expr};
use rum_core::{Atom, Expr};

pub(in crate::runtime) fn evaluate(session: &mut Session, expr: Expr) -> Result<Expr, EvalError> {
    let machine = Machine::new(session, expr)?;
    machine.drive(session)
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Machine {
    pub(in crate::runtime) program: Program,
    pub(in crate::runtime) frames: Vec<Frame>,
    pub(in crate::runtime) values: Vec<Expr>,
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
        })
    }

    fn drive(mut self, session: &mut Session) -> Result<Expr, EvalError> {
        let outcome = self.run_until_input(session);
        if matches!(outcome, Err(EvalError::InputRequired { .. })) {
            crate::resume_or_suspend!(insert session, InputFrame(Mutex::new(Some(self))));
        }
        outcome
    }

    pub(in crate::runtime) fn run_until_input(
        &mut self,
        session: &mut Session,
    ) -> Result<Expr, EvalError> {
        if session.has_up_value_definitions {
            return Err(error("sessions with upvalues are unsupported"));
        }
        while let Some(frame) = self.frames.last_mut() {
            let code = match frame {
                Frame::Each(each) => {
                    if let Some(code) = each.advance(session, &mut self.values)? {
                        self.frames.push(Frame::Code(code));
                    } else {
                        self.frames.pop();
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
                self.frames.pop();
                continue;
            };
            code.pc += 1;
            match instruction {
                Instruction::Push(value) => {
                    if let Some(name) = expr_as_symbol(value) {
                        require_stable_symbol(session, name)?;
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
                Instruction::List(n) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    self.values.push(Expr::call(system_expr("List"), args));
                }
                Instruction::Plus(n) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    if !args
                        .iter()
                        .all(|arg| matches!(arg, Expr::Atom(Atom::Integer(_))))
                    {
                        return Err(error("Plus requires integer operands"));
                    }
                    self.values.push(dispatch(session, "Plus", args.into())?);
                }
                Instruction::Define(id) => {
                    let def = &self.program.definitions[*id];
                    let args = vec![def.lhs.clone(), def.rhs.clone()];
                    self.values
                        .push(dispatch(session, "SetDelayed", args.into())?);
                }
                Instruction::Call(name) => {
                    let arg = pop(&mut self.values, code.base)?;
                    let name = *name;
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
                    };
                    let list = pop(&mut self.values, code.base)?;
                    if let Err(denied) = admitted(session, name)? {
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
                    let each = Each::new(
                        *mode,
                        *body,
                        args,
                        self.values.len(),
                        code.locals.clone(),
                        trace,
                    );
                    self.frames.push(Frame::Each(each));
                }
                Instruction::InputString(n) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    self.values
                        .push(dispatch(session, "InputString", args.into())?);
                }
                Instruction::Sequence(end) => {
                    if let Err(denied) = admitted(session, "CompoundExpression")? {
                        self.values.push(denied);
                        code.pc = *end;
                    }
                }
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

fn pop(values: &mut Vec<Expr>, base: usize) -> Result<Expr, EvalError> {
    if values.len() <= base {
        return Err(error("missing operand"));
    }
    values.pop().ok_or_else(|| error("missing operand"))
}

fn take(values: &mut Vec<Expr>, base: usize, count: usize) -> Result<Vec<Expr>, EvalError> {
    let start = values
        .len()
        .checked_sub(count)
        .filter(|start| *start >= base)
        .ok_or_else(|| error("missing operands"))?;
    Ok(values.split_off(start))
}

/// The input driver keeps its Arc rooted during resume. Move the stacks out
/// once, releasing the lock before any more guest work or root visitation.
#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct InputFrame(Mutex<Option<Machine>>);

impl SuspensionFrame for InputFrame {
    fn resume(
        self: Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> FrameAction {
        let result = outcome.and_then(|value| {
            let mut machine = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .ok_or_else(|| error("VM input continuation was already consumed"))?;
            if session.tracing_enabled != machine.program.tracing {
                return Err(error(
                    "changing tracing during a VM input wait is unsupported",
                ));
            }
            machine.values.push(value);
            machine.drive(session)
        });
        FrameAction::complete(result)
    }
}
