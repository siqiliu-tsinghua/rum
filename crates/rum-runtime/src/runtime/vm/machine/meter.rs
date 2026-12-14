//! The armed specialization follows the same lexical ranges as Stack[].
//! A parked continuation retains the token but has no live execution guards.
use super::{Code, Frame, Machine, error, native::Binding};
use crate::runtime::accounting_mode::{AccountingMode, AccountingShadow};
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::vm::{
    bytecode::{Block, Stamp},
    control::Held,
};
use crate::runtime::{BuiltinFn, EvalError, Session};
use rum_core::{Expr, SharedArgs, Symbol};

type Guard = <AccountingShadow as AccountingMode>::StackGuard;

#[derive(rum_derive::FrameRootTrace)]
struct Level {
    frame: usize,
    block: usize,
    range: usize,
    guard: Guard,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime::vm) struct Meter {
    token: AccountingShadow,
    levels: Vec<Level>,
}

impl Meter {
    pub(super) fn park(&mut self) {
        self.levels.clear();
    }

    pub(in crate::runtime::vm) fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        visitor.visit_vm_capacity(self.levels.capacity(), size_of::<Level>());
    }

    fn enter(&mut self, depth: usize, frame: usize, block: usize, range: usize) {
        if self
            .levels
            .get(depth)
            .is_some_and(|l| (l.frame, l.block, l.range) == (frame, block, range))
        {
            return;
        }
        self.levels.truncate(depth);
        self.levels.push(Level {
            frame,
            block,
            range,
            guard: self.token.stack_push(true),
        });
    }
}

impl Machine {
    pub(in crate::runtime::vm) fn meter_levels(&mut self, s: &mut Session) {
        let meter = self
            .state
            .get_or_insert_default()
            .meter
            .get_or_insert_with(|| Meter {
                token: s.ensure_accounting_shadow(),
                levels: Vec::new(),
            });
        let mut depth = 0;
        for (frame, f) in self.frames.iter().enumerate() {
            let Frame::Code(code) = f else { continue };
            let block = &self.program.blocks[code.block];
            meter.enter(depth, frame, code.block, 0);
            depth += 1;
            for (i, (start, end, _)) in block.sources.iter().enumerate().rev() {
                if *start <= code.last_pc && code.last_pc < *end {
                    meter.enter(depth, frame, code.block, i + 1);
                    depth += 1;
                }
            }
        }
        meter.levels.truncate(depth);
    }

    pub(in crate::runtime::vm) fn accounted_compound(
        &mut self,
        s: &mut Session,
        name: Symbol,
        handler: BuiltinFn,
        args: SharedArgs,
        enclosing: usize,
    ) -> Result<(), EvalError> {
        self.native_call(
            s,
            name,
            Binding::Companion(Stamp::new(s)),
            handler,
            args,
            enclosing,
        )
    }
}

impl Session {
    pub(in crate::runtime::vm) fn vm_accounted_compound(&self, name: Symbol) -> bool {
        self.current_memory_limit.is_some()
            && name.is_system_name("CompoundExpression")
            && self
                .accounting_route
                .as_ref()
                .is_some_and(|r| r.adapters.iter().any(|(symbol, _)| *symbol == name))
    }
}

impl Code {
    /// Only the raw guard needs to splice. Prepared controls have already
    /// performed Evaluate/Unevaluated handling and Sequence normalization.
    pub(super) fn compound_arguments(
        &self,
        s: &Session,
        block: &Block,
        name: Symbol,
    ) -> Result<SharedArgs, EvalError> {
        let source = block.sources.iter().filter(|(start,_,_)| *start == self.last_pc)
            .map(|(_,_,expr)| expr).chain(block.root.iter())
            .find(|expr| matches!(expr, Expr::Call {head,..} if crate::runtime::expr_as_symbol(head) == Some(&name)))
            .ok_or_else(|| error("missing guarded compound source"))?;
        let Expr::Call { args, .. } =
            Held::instantiate_source(source, &block.parameters, &self.locals)
        else {
            return Err(error("invalid guarded compound source"));
        };
        if s.attribute_set_for_symbol(&name).sequence_hold() {
            return Ok(args);
        }
        Ok(crate::runtime::vm::guest::user_arguments(args.to_vec()))
    }
}
