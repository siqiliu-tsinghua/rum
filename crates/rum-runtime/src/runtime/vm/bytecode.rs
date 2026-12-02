//! Compile lowered expressions. Blocks refer to one another by index so guest
//! recursion and nested callbacks never recurse through the Rust interpreter.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session, call_items_with_head, expr_as_symbol, system_expr};
use rum_core::{Atom, Expr, Symbol};

use super::error;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Parameter {
    Named(Symbol),
    Slot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Traversal {
    Map,
    Scan,
}

#[derive(Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Instruction {
    Push(Expr),
    Local(usize),
    Discard,
    List(usize),
    Plus(usize),
    Define(usize),
    Call(Symbol),
    Each(Traversal, usize, Vec<usize>),
    InputString(usize),
    /// Jump over held operands on a denied CompoundExpression.
    Sequence(usize),
    /// An expression's path in the instantiated trace source for this block.
    TracePass(Vec<usize>),
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Definition {
    pub lhs: Expr,
    pub rhs: Expr,
    pub body: usize,
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Program {
    pub blocks: Vec<Vec<Instruction>>,
    pub(super) definitions: Vec<Definition>,
    pub entry: usize,
    pub(super) tracing: bool,
}

impl Program {
    pub(in crate::runtime) fn compile(session: &Session, expr: &Expr) -> Result<Self, EvalError> {
        let mut program = Self {
            tracing: session.tracing_enabled,
            ..Self::default()
        };
        program.entry = program.block(session, expr, &[], true)?;
        Ok(program)
    }

    fn block(
        &mut self,
        session: &Session,
        expr: &Expr,
        locals: &[Parameter],
        top: bool,
    ) -> Result<usize, EvalError> {
        let mut block = Compiler {
            program: self,
            session,
            locals,
            code: Vec::new(),
            path: Vec::new(),
        };
        block.emit(expr, top)?;
        let code = block.code;
        let index = self.blocks.len();
        self.blocks.push(code);
        Ok(index)
    }

    /// The code cache is local to this evaluation. The session's downvalues
    /// select the actual lhs and rhs, including after a redefinition or restore.
    pub(super) fn definition(
        &mut self,
        session: &Session,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Result<usize, EvalError> {
        if let Some(id) = self
            .definitions
            .iter()
            .position(|d| &d.lhs == lhs && &d.rhs == rhs)
        {
            return Ok(id);
        }
        let (_, parameter) = unary_pattern(lhs)?;
        let body = self.block(session, rhs, parameter.as_slice(), false)?;
        let id = self.definitions.len();
        self.definitions.push(Definition {
            lhs: lhs.clone(),
            rhs: rhs.clone(),
            body,
        });
        Ok(id)
    }
}

/// A literal argument has no parameter. A named blank binds only its own rhs.
pub(super) fn unary_pattern(lhs: &Expr) -> Result<(&Expr, Option<Parameter>), EvalError> {
    let Expr::Call { head, args } = lhs else {
        return Err(error("expected a unary definition"));
    };
    binder(head)?;
    let [arg] = args.as_ref() else {
        return Err(error("expected a unary definition"));
    };
    if matches!(
        arg,
        Expr::Atom(Atom::Integer(_) | Atom::String(_) | Atom::Symbol(_))
    ) {
        return Ok((arg, None));
    }
    if let Some([param, blank]) = call_items_with_head(arg, &system_expr("Pattern")) {
        if matches!(call_items_with_head(blank, &system_expr("Blank")), Some([])) {
            return Ok((arg, Some(Parameter::Named(binder(param)?))));
        }
    }
    Err(error("expected a literal or a named, untyped single blank"))
}

fn binder(expr: &Expr) -> Result<Symbol, EvalError> {
    expr_as_symbol(expr)
        .copied()
        .filter(|s| !s.is_system())
        .ok_or_else(|| error("expected a user symbol"))
}

struct Compiler<'a> {
    program: &'a mut Program,
    session: &'a Session,
    locals: &'a [Parameter],
    code: Vec<Instruction>,
    path: Vec<usize>,
}

impl Compiler<'_> {
    fn child(&mut self, expr: &Expr, index: usize, top: bool) -> Result<(), EvalError> {
        self.path.push(index);
        self.emit(expr, top)?;
        self.path.pop();
        Ok(())
    }

    fn emit(&mut self, expr: &Expr, top: bool) -> Result<(), EvalError> {
        if self.session.native_stack_budget_exhausted() {
            return Err(EvalError::StackLimitExceeded {
                limit: self.session.resource_limits.native_stack_limit,
            });
        }
        let (name, args) = match expr {
            Expr::Atom(Atom::Symbol(name)) => {
                let slot = self
                    .locals
                    .iter()
                    .rposition(|p| *p == Parameter::Named(*name));
                self.code.push(match slot {
                    Some(slot) => Instruction::Local(slot),
                    None => Instruction::Push(expr.clone()),
                });
                return Ok(());
            }
            Expr::Atom(Atom::Integer(_) | Atom::String(_)) => {
                self.code.push(Instruction::Push(expr.clone()));
                return Ok(());
            }
            Expr::Atom(_) => return Err(error("unsupported literal")),
            Expr::Call { head, args } => (
                expr_as_symbol(head).ok_or_else(|| error("unsupported computed head"))?,
                args.as_ref(),
            ),
        };
        if !name.is_system() {
            let [arg] = args else {
                return Err(error("expected a unary user call"));
            };
            if self.locals.contains(&Parameter::Named(*name)) {
                return Err(error("unsupported computed head"));
            }
            self.child(arg, 0, false)?;
            self.code.push(Instruction::Call(*name));
        } else {
            match (name.name(), args) {
                ("Slot", [index])
                    if *index == Expr::small_integer(1)
                        && self.locals.last() == Some(&Parameter::Slot) =>
                {
                    self.code.push(Instruction::Local(self.locals.len() - 1));
                    return Ok(());
                }
                ("Plus" | "List", _) => {
                    for (i, arg) in args.iter().enumerate() {
                        self.child(arg, i, false)?;
                    }
                    self.code.push(if name.is_system_name("List") {
                        Instruction::List(args.len())
                    } else {
                        Instruction::Plus(args.len())
                    });
                }
                ("CompoundExpression", [prefix @ .., last]) => {
                    let start = self.code.len();
                    self.code.push(Instruction::Sequence(start));
                    for (i, arg) in prefix.iter().enumerate() {
                        self.child(arg, i, top)?;
                        self.code.push(Instruction::Discard);
                    }
                    self.child(last, prefix.len(), top)?;
                    self.code[start] = Instruction::Sequence(self.code.len());
                }
                ("SetDelayed", [lhs, rhs]) if top => {
                    let id = self.program.definition(self.session, lhs, rhs)?;
                    self.code.push(Instruction::Define(id));
                }
                ("Map" | "Scan", [function, source]) => {
                    let (param, body) =
                        match call_items_with_head(function, &system_expr("Function")) {
                            Some([body]) => (Parameter::Slot, body),
                            Some([param, body]) => (Parameter::Named(binder(param)?), body),
                            _ => return Err(error("expected a unary Function callback")),
                        };
                    let mut locals = self.locals.to_vec();
                    locals.push(param);
                    let body = self.program.block(self.session, body, &locals, false)?;
                    self.child(source, 1, false)?;
                    let mode = if name.is_system_name("Map") {
                        Traversal::Map
                    } else {
                        Traversal::Scan
                    };
                    let path = if self.program.tracing {
                        self.path.clone()
                    } else {
                        Vec::new()
                    };
                    self.code.push(Instruction::Each(mode, body, path));
                    return Ok(()); // Each publishes the traversal's intermediate and final passes.
                }
                ("InputString", [] | [_]) => {
                    if let [prompt] = args {
                        self.child(prompt, 0, false)?;
                    }
                    self.code.push(Instruction::InputString(args.len()));
                }
                _ => {
                    return Err(error(&format!(
                        "unsupported call {name} with {} arguments in this position",
                        args.len()
                    )));
                }
            }
        }
        if self.program.tracing {
            self.code.push(Instruction::TracePass(self.path.clone()));
        }
        Ok(())
    }
}
