use rum_core::{Expr, SharedArgs, Symbol};
use rum_runtime::kernel_api::{is_system_symbol_name, system_expr};

use super::VmResult;
use super::bytecode::{BlockId, Traversal};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    Call(Symbol, Expr),
    Callback(Traversal, Expr),
    Read(String),
}

#[derive(Debug)]
pub(super) enum Frame {
    Code(Code),
    Each(Each),
}

#[derive(Debug)]
pub(super) struct Code {
    pub block: BlockId,
    pub pc: usize,
    pub base: usize,
    pub locals: Vec<Expr>,
}

impl Code {
    pub fn new(block: BlockId, base: usize, locals: Vec<Expr>) -> Self {
        Self {
            block,
            pc: 0,
            base,
            locals,
        }
    }
}

/// Between callbacks the Map prefix lives on the value stack starting at base.
/// A Scan removes each returned value before visiting the next element.
#[derive(Debug)]
pub(super) struct Each {
    mode: Traversal,
    body: BlockId,
    elements: SharedArgs,
    next: usize,
    base: usize,
    captures: Vec<Expr>,
}

impl Each {
    pub fn new(
        mode: Traversal,
        body: BlockId,
        source: Expr,
        base: usize,
        captures: Vec<Expr>,
    ) -> VmResult<Self> {
        let Expr::Call { head, args } = source else {
            return Err("expected a list");
        };
        if !is_system_symbol_name(&head, "List") {
            return Err("expected a list");
        }
        Ok(Self {
            mode,
            body,
            elements: args,
            next: 0,
            base,
            captures,
        })
    }

    pub fn advance(
        &mut self,
        values: &mut Vec<Expr>,
        trace: &mut Vec<Event>,
    ) -> VmResult<Option<Code>> {
        let results = match self.mode {
            Traversal::Map => self.next,
            Traversal::Scan => usize::from(self.next > 0),
        };
        if values.len().checked_sub(self.base) != Some(results) {
            return Err("callback result count disagrees with traversal cursor");
        }
        if self.mode == Traversal::Scan && results > 0 {
            values.pop();
        }
        if let Some(arg) = self.elements.get(self.next) {
            self.next += 1;
            trace.push(Event::Callback(self.mode, arg.clone()));
            let mut locals = self.captures.clone();
            locals.push(arg.clone());
            return Ok(Some(Code::new(self.body, values.len(), locals)));
        }
        let result = match self.mode {
            Traversal::Map => Expr::call(system_expr("List"), values.split_off(self.base)),
            Traversal::Scan => system_expr("Null"),
        };
        values.push(result);
        Ok(None)
    }
}
