use rum_core::{Atom, Expr, Symbol};
use rum_runtime::kernel_api::{call_items_with_head, expr_as_symbol, system_expr};

use super::VmResult;

pub(super) type BlockId = usize;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Parameter {
    Named(Symbol),
    Slot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Traversal {
    Map,
    Scan,
}

#[derive(Debug)]
pub(super) enum Pattern {
    Exact(Expr),
    Blank,
}

#[derive(Debug)]
pub(super) enum Instruction {
    Push(Expr),
    Local(usize),
    Discard,
    List(usize),
    Plus(usize),
    Define(Symbol, Pattern, BlockId),
    Call(Symbol),
    Each(Traversal, BlockId),
    InputString,
}

#[derive(Debug, Default)]
pub(super) struct Program {
    pub blocks: Vec<Vec<Instruction>>,
    pub entry: BlockId,
}

impl Program {
    pub fn compile(expr: &Expr) -> VmResult<Self> {
        let mut program = Self::default();
        program.entry = program.block(expr, &[], true)?;
        Ok(program)
    }

    fn block(&mut self, expr: &Expr, locals: &[Parameter], top_level: bool) -> VmResult<BlockId> {
        let mut code = Vec::new();
        self.emit(expr, locals, top_level, &mut code)?;
        let id = self.blocks.len();
        self.blocks.push(code);
        Ok(id)
    }

    fn emit(
        &mut self,
        expr: &Expr,
        locals: &[Parameter],
        top_level: bool,
        code: &mut Vec<Instruction>,
    ) -> VmResult<()> {
        let (name, args) = match expr {
            Expr::Atom(Atom::Symbol(name)) => {
                let slot = locals
                    .iter()
                    .rposition(|local| *local == Parameter::Named(*name));
                code.push(match slot {
                    Some(slot) => Instruction::Local(slot),
                    None => Instruction::Push(expr.clone()),
                });
                return Ok(());
            }
            Expr::Atom(Atom::Integer(_) | Atom::String(_)) => {
                code.push(Instruction::Push(expr.clone()));
                return Ok(());
            }
            Expr::Atom(_) => return Err("unsupported literal"),
            Expr::Call { head, args } => (expr_as_symbol(head).ok_or("computed head")?, &args[..]),
        };
        if !name.is_system() {
            let [arg] = args else {
                return Err("expected unary user call");
            };
            if locals.contains(&Parameter::Named(*name)) {
                return Err("computed head");
            }
            self.emit(arg, locals, false, code)?;
            code.push(Instruction::Call(*name));
            return Ok(());
        }
        match (name.name(), args) {
            ("Slot", [index])
                if *index == Expr::small_integer(1) && locals.last() == Some(&Parameter::Slot) =>
            {
                code.push(Instruction::Local(locals.len() - 1));
            }
            ("Plus" | "List", _) => {
                for arg in args {
                    self.emit(arg, locals, false, code)?;
                }
                code.push(if name.is_system_name("List") {
                    Instruction::List(args.len())
                } else {
                    Instruction::Plus(args.len())
                });
            }
            ("CompoundExpression", [prefix @ .., last]) => {
                for expr in prefix {
                    self.emit(expr, locals, top_level, code)?;
                    code.push(Instruction::Discard);
                }
                self.emit(last, locals, top_level, code)?;
            }
            ("SetDelayed", [lhs, rhs]) if top_level => {
                code.push(self.definition(lhs, rhs)?);
            }
            ("Map" | "Scan", [function, source]) => {
                let (param, body) = match call_items_with_head(function, &system_expr("Function")) {
                    Some([body]) => (Parameter::Slot, body),
                    Some([param, body]) => (Parameter::Named(binder(param)?), body),
                    _ => return Err("expected a unary Function callback"),
                };
                let mut callback_locals = locals.to_vec();
                callback_locals.push(param);
                let callback = self.block(body, &callback_locals, false)?;
                self.emit(source, locals, false, code)?;
                let traversal = if name.is_system_name("Map") {
                    Traversal::Map
                } else {
                    Traversal::Scan
                };
                code.push(Instruction::Each(traversal, callback));
            }
            ("InputString", [] | [_]) => {
                if let [prompt] = args {
                    self.emit(prompt, locals, false, code)?;
                } else {
                    code.push(Instruction::Push(Expr::string("")));
                }
                code.push(Instruction::InputString);
            }
            _ => return Err("unsupported system call, arity or definition position"),
        }
        Ok(())
    }

    fn definition(&mut self, lhs: &Expr, rhs: &Expr) -> VmResult<Instruction> {
        let Expr::Call { head, args } = lhs else {
            return Err("expected unary definition");
        };
        let name = binder(head)?;
        let [arg] = &args[..] else {
            return Err("expected unary definition");
        };
        let (pattern, binding) = match arg {
            Expr::Atom(Atom::Integer(_) | Atom::String(_) | Atom::Symbol(_)) => {
                (Pattern::Exact(arg.clone()), None)
            }
            _ => {
                let Some([param, blank]) = call_items_with_head(arg, &system_expr("Pattern"))
                else {
                    return Err("expected literal or named blank");
                };
                if !matches!(call_items_with_head(blank, &system_expr("Blank")), Some([])) {
                    return Err("expected untyped single blank");
                }
                (Pattern::Blank, Some(Parameter::Named(binder(param)?)))
            }
        };
        let body = self.block(rhs, binding.as_slice(), false)?;
        Ok(Instruction::Define(name, pattern, body))
    }
}

fn binder(expr: &Expr) -> VmResult<Symbol> {
    expr_as_symbol(expr)
        .copied()
        .filter(|name| !name.is_system())
        .ok_or("expected user symbol")
}
