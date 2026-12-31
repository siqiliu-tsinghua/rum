//! Terminal string and script option consumers. The snapshot and the
//! resolved prefix occupy a single vector. Nothing borrows the values
//! until the final checked handoff to the certified consumer.
use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::options::OptionReentry;
use crate::runtime::vm::reconstruct::library::{self, Cursor, Next};

#[derive(rum_derive::FrameRootTrace)]
struct Terminal<R: OptionReentry> {
    owner: R,
    generation: u64,
    head: Expr,
    args: SharedArgs,
    rules: Vec<Expr>,
    index: usize,
}

impl Session {
    pub(in crate::runtime) fn vm_terminal_options<R: OptionReentry>(
        &mut self,
        owner: R,
        head: &Expr,
        args: &[Expr],
        explicit: &[Expr],
    ) -> Result<Expr, EvalError> {
        let mut rules = self.option_rule_exprs_for_symbol(&Symbol::system(owner.symbol_name()));
        rules.extend_from_slice(explicit);
        let Some((index, body)) = next_delayed(&rules, 0) else {
            return owner.resume(self, head, args, RetainedOptions { values: &rules });
        };
        let cursor = Box::new(Terminal {
            owner,
            generation: self.option_domain_generation(),
            head: head.clone(),
            args: args.to_vec().into(),
            rules,
            index,
        });
        self.vm_request_option(body, cursor)
    }
}

fn next_delayed(rules: &[Expr], from: usize) -> Option<(usize, Expr)> {
    rules
        .iter()
        .enumerate()
        .skip(from)
        .find_map(|(index, rule)| match rule {
            Expr::Call { head, args }
                if args.len() == 2 && is_system_symbol_name(head, "RuleDelayed") =>
            {
                Some((index, args[1].clone()))
            }
            _ => None,
        })
}

impl<R: OptionReentry> Cursor for Terminal<R> {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        if !s.check_option_resume::<R>(self.generation) {
            return Ok(Next::Done(system_expr("$Failed")));
        }
        let (Some(Expr::Call { args, .. }), Some(value)) = (self.rules.get(self.index), answer)
        else {
            return Err(EvalError::VmError("missing delayed option operand".into()));
        };
        self.rules[self.index] = Expr::call(system_expr("Rule"), vec![args[0].clone(), value]);
        if let Some((index, body)) = next_delayed(&self.rules, self.index + 1) {
            self.index = index;
            return Ok(Next::Call(body, self));
        }
        self.owner
            .resume(
                s,
                &self.head,
                &self.args,
                RetainedOptions {
                    values: &self.rules,
                },
            )
            .map(Next::Done)
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.rules.capacity(), size_of::<Expr>());
        library::visit_args(&self.args, v);
    }
}
