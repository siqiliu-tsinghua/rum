use std::collections::{HashMap, VecDeque};

use rum_core::{Atom, BigInt, Expr, Symbol};
use rum_runtime::RuntimeInputRequest;
use rum_runtime::kernel_api::{expr_as_exact_integer, render_input_like_expr, system_expr};

use super::VmResult;
use super::bytecode::{BlockId, Instruction, Pattern, Program};
use super::frames::{Code, Each, Event, Frame};

#[derive(Debug, Default)]
struct DownValues {
    exact: HashMap<Expr, BlockId>,
    blank: Option<BlockId>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Completed {
    pub value: Expr,
    pub trace: Vec<Event>,
}

#[derive(Debug)]
pub(super) enum Outcome {
    Done(Completed),
    Suspended(Paused),
}

/// Ownership moves to the host at a read and back to the driver for one reply.
#[derive(Debug)]
pub(super) struct Paused {
    pub request: RuntimeInputRequest,
    machine: Machine,
}

impl Paused {
    pub fn resume(mut self, line: &str) -> VmResult<Outcome> {
        self.machine.values.push(Expr::string(line));
        self.machine.run(&mut VecDeque::new())
    }

    pub fn frames(&self) -> &[Frame] {
        &self.machine.frames
    }

    pub fn operands(&self) -> &[Expr] {
        &self.machine.values
    }

    pub fn trace(&self) -> &[Event] {
        &self.machine.trace
    }
}

#[derive(Debug)]
pub(super) struct Machine {
    program: Program,
    definitions: HashMap<Symbol, DownValues>,
    frames: Vec<Frame>,
    values: Vec<Expr>,
    trace: Vec<Event>,
}

impl Machine {
    pub fn new(program: Program) -> Self {
        let root = Code::new(program.entry, 0, Vec::new());
        Self {
            program,
            definitions: HashMap::new(),
            frames: vec![Frame::Code(root)],
            values: Vec::new(),
            trace: Vec::new(),
        }
    }

    pub fn run(mut self, queued: &mut VecDeque<&str>) -> VmResult<Outcome> {
        while let Some(frame) = self.frames.last_mut() {
            let code = match frame {
                Frame::Code(code) => code,
                Frame::Each(each) => {
                    if let Some(callback) = each.advance(&mut self.values, &mut self.trace)? {
                        self.frames.push(Frame::Code(callback));
                    } else {
                        self.frames.pop();
                    }
                    continue;
                }
            };
            let block = self
                .program
                .blocks
                .get(code.block)
                .ok_or("unknown code block")?;
            let Some(instruction) = block.get(code.pc) else {
                if self.values.len().checked_sub(code.base) != Some(1) {
                    return Err("code block must return exactly one value");
                }
                self.frames.pop();
                continue;
            };
            code.pc += 1;
            match instruction {
                Instruction::Push(value) => self.values.push(value.clone()),
                Instruction::Local(slot) => {
                    let value = code.locals.get(*slot).ok_or("unbound lexical slot")?;
                    self.values.push(value.clone());
                }
                Instruction::Discard => {
                    pop(&mut self.values, code.base)?;
                }
                Instruction::List(count) => {
                    let args = take(&mut self.values, code.base, *count)?;
                    self.values.push(Expr::call(system_expr("List"), args));
                }
                Instruction::Plus(count) => {
                    let mut sum = BigInt::from(0);
                    for arg in take(&mut self.values, code.base, *count)? {
                        sum += expr_as_exact_integer(&arg).ok_or("Plus requires integers")?;
                    }
                    self.values.push(Expr::integer(sum));
                }
                Instruction::Define(name, pattern, block) => {
                    let rules = self.definitions.entry(*name).or_default();
                    match pattern {
                        Pattern::Exact(key) => {
                            rules.exact.insert(key.clone(), *block);
                        }
                        Pattern::Blank => rules.blank = Some(*block),
                    }
                    self.values.push(system_expr("Null"));
                }
                Instruction::Call(name) => {
                    let arg = pop(&mut self.values, code.base)?;
                    let rules = self.definitions.get(name);
                    let callee = if let Some(&id) = rules.and_then(|r| r.exact.get(&arg)) {
                        Code::new(id, self.values.len(), Vec::new())
                    } else if let Some(id) = rules.and_then(|r| r.blank) {
                        Code::new(id, self.values.len(), vec![arg.clone()])
                    } else {
                        self.values
                            .push(Expr::call(Expr::Atom(Atom::Symbol(*name)), vec![arg]));
                        continue;
                    };
                    self.trace.push(Event::Call(*name, arg));
                    self.frames.push(Frame::Code(callee));
                }
                Instruction::Each(mode, body) => {
                    let source = pop(&mut self.values, code.base)?;
                    let each =
                        Each::new(*mode, *body, source, self.values.len(), code.locals.clone())?;
                    self.frames.push(Frame::Each(each));
                }
                Instruction::InputString => {
                    let prompt = match pop(&mut self.values, code.base)? {
                        Expr::Atom(Atom::String(text)) => text,
                        other => render_input_like_expr(&other),
                    };
                    self.trace.push(Event::Read(prompt.clone()));
                    if let Some(line) = queued.pop_front() {
                        self.values.push(Expr::string(line));
                    } else {
                        return Ok(Outcome::Suspended(Paused {
                            request: RuntimeInputRequest::new(prompt),
                            machine: self,
                        }));
                    }
                }
            }
        }
        Ok(Outcome::Done(Completed {
            value: pop(&mut self.values, 0)?,
            trace: self.trace,
        }))
    }
}

fn pop(values: &mut Vec<Expr>, base: usize) -> VmResult<Expr> {
    if values.len() <= base {
        return Err("missing operand");
    }
    values.pop().ok_or("missing operand")
}

fn take(values: &mut Vec<Expr>, base: usize, count: usize) -> VmResult<Vec<Expr>> {
    let start = values
        .len()
        .checked_sub(count)
        .filter(|start| *start >= base);
    Ok(values.split_off(start.ok_or("missing operands")?))
}
