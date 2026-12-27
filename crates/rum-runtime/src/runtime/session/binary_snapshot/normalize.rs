//! Bottom-up match normalization for frozen LHSs. Keep unchanged subtrees
//! shared. A changed argument or an attribute that changes argument order
//! is the only reason to copy a call's argument buffer.

use super::{Budget, Expr, Phase, Result, Session};
use crate::runtime::{Attribute, AttributeSet, expr_as_symbol, is_system_symbol_name};

mod order;
mod sort;

struct Frame<'a> {
    head: &'a Expr,
    args: &'a [Expr],
    next: usize,
    changed_head: Option<Expr>,
    changed_args: Option<Vec<Expr>>,
}

pub(super) fn changed<const VERSION: u16>(
    stage: &Session,
    mut expr: &Expr,
    budget: &Budget<VERSION>,
) -> Result<Option<Expr>> {
    let mut parents = budget.stack();
    loop {
        budget.poll(Phase::Normalize)?;
        if let Expr::Call { head, args } = expr {
            parents.push(Frame {
                head,
                args,
                next: 0,
                changed_head: None,
                changed_args: None,
            })?;
            expr = head;
            continue;
        }
        let mut value = None;
        loop {
            let Some(mut frame) = parents.pop() else {
                return Ok(value);
            };
            if frame.next == 0 {
                frame.changed_head = value;
            } else {
                let index = frame.next - 1;
                if value.is_some() && frame.changed_args.is_none() {
                    let mut prefix = budget.vec(frame.args.len())?;
                    copy_args(&mut prefix, &frame.args[..index], budget)?;
                    frame.changed_args = Some(prefix);
                }
                if let Some(args) = &mut frame.changed_args {
                    args.push(match value {
                        Some(item) => item,
                        None => budget.copy_expr(&frame.args[index])?,
                    });
                }
            }
            if let Some(child) = frame.args.get(frame.next) {
                frame.next += 1;
                parents.push(frame)?;
                expr = child;
                break;
            }
            value = frame.finish(stage, budget)?;
            if let Some(call) = &value {
                budget.cleanup.keep(call, parents.len() + 1, budget)?;
            }
        }
    }
}

fn copy_args<const VERSION: u16>(
    result: &mut Vec<Expr>,
    args: &[Expr],
    budget: &Budget<VERSION>,
) -> Result<()> {
    for arg in args {
        budget.poll(Phase::Normalize)?;
        result.push(budget.copy_expr(arg)?);
    }
    Ok(())
}

impl Frame<'_> {
    fn finish<const VERSION: u16>(
        mut self,
        stage: &Session,
        budget: &Budget<VERSION>,
    ) -> Result<Option<Expr>> {
        budget.poll(Phase::Normalize)?;
        let head = self.changed_head.as_ref().unwrap_or(self.head);
        let attrs = attributes(stage, head, budget)?;
        if attrs.contains(Attribute::Flat) || attrs.contains(Attribute::Orderless) {
            let input = self.changed_args.as_deref().unwrap_or(self.args);
            let nested = |h: &Expr| {
                if attrs.contains(Attribute::Flat) {
                    order::same_head(h, head, budget)
                } else {
                    Ok(false)
                }
            };
            let mut count = 0usize;
            for arg in input {
                budget.poll(Phase::Normalize)?;
                let add = match arg {
                    Expr::Call { head: h, args } if nested(h)? => args.len(),
                    _ => 1,
                };
                count = count.checked_add(add).ok_or("invalid flat arity")?;
            }
            let mut out = budget.vec(count)?;
            for arg in input {
                budget.poll(Phase::Normalize)?;
                match arg {
                    Expr::Call { head: h, args } if nested(h)? => {
                        copy_args(&mut out, args, budget)?
                    }
                    _ => out.push(budget.copy_expr(arg)?),
                }
            }
            if attrs.contains(Attribute::Orderless) {
                budget.scratch(|| sort::sort(&mut out, budget))?;
            }
            if is_system_symbol_name(head, "List") {
                let mut keep = 0;
                for i in 0..out.len() {
                    budget.poll(Phase::Normalize)?;
                    if !is_system_symbol_name(&out[i], "Nothing") {
                        out.swap(i, keep);
                        keep += 1;
                    }
                }
                out.truncate(keep);
            }
            self.changed_args = Some(out);
        }
        if self.changed_head.is_none() && self.changed_args.is_none() {
            return Ok(None);
        }
        // A compiled Exact, condition or head constraint can keep this
        // normalized call alive even after the normalized root is dropped.
        let shell = size_of::<Expr>() + size_of::<Vec<Expr>>() + 4 * size_of::<usize>();
        budget.charge(shell)?;
        budget.derived(shell)?;
        let head = match self.changed_head {
            Some(head) => head,
            None => budget.copy_expr(self.head)?,
        };
        let args = match self.changed_args {
            Some(args) => args,
            None => {
                let mut args = budget.vec(self.args.len())?;
                copy_args(&mut args, self.args, budget)?;
                args
            }
        };
        budget.derived(
            args.capacity()
                .checked_mul(size_of::<Expr>())
                .ok_or(super::budget::MEMORY)?,
        )?;
        Ok(Some(Expr::call(head, args)))
    }
}

// Avoid growing the process-wide dense symbol cache or entering the normal
// interner for catalog keys. Only Flat and Orderless affect this walk.
fn attributes<const VERSION: u16>(
    stage: &Session,
    head: &Expr,
    budget: &Budget<VERSION>,
) -> Result<AttributeSet> {
    use crate::runtime::{core_builtin_specs, stdlib_builtin_attribute_specs};
    let empty = AttributeSet::empty();
    if let Some(symbol) = expr_as_symbol(head) {
        if let Some(attrs) = stage.attributes.get(symbol) {
            return Ok(*attrs);
        }
        if !symbol.is_system() {
            return Ok(empty);
        }
        // The catalog map also gives the last declaration precedence.
        if let Some(spec) = core_builtin_specs()
            .iter()
            .rev()
            .find(|s| s.name == symbol.name())
        {
            return Ok(spec.attributes);
        }
        let specs = stdlib_builtin_attribute_specs();
        return Ok(specs
            .binary_search_by(|s| s.name.cmp(symbol.name()))
            .map_or(empty, |i| specs[i].attributes));
    }

    let Expr::Call { head, args } = head else {
        return Ok(empty);
    };
    if !is_system_symbol_name(head, "Function") {
        return Ok(empty);
    }
    let spec = match args.as_slice() {
        [first, spec] if !parameters(first, budget)? => spec,
        [first, _, spec] if parameters(first, budget)? => spec,
        _ => return Ok(empty),
    };
    let list = match spec {
        Expr::Call { head, args } if is_system_symbol_name(head, "List") => args.as_slice(),
        _ => std::slice::from_ref(spec),
    };
    let mut attrs = empty;
    for expr in list {
        budget.poll(Phase::Normalize)?;
        let attr = match expr {
            Expr::Atom(super::Atom::Symbol(symbol)) if symbol.is_system() => {
                Attribute::parse_name(symbol.name())
            }
            Expr::Atom(super::Atom::String(name)) => Attribute::parse_name(name),
            _ => None,
        };
        let Some(attr) = attr else {
            return Ok(empty);
        };
        attrs.insert(attr);
    }
    Ok(attrs)
}

fn parameters<const VERSION: u16>(expr: &Expr, budget: &Budget<VERSION>) -> Result<bool> {
    if let Expr::Call { head, args } = expr {
        if is_system_symbol_name(head, "List") {
            for arg in args {
                budget.poll(Phase::Normalize)?;
                if expr_as_symbol(arg).is_none() {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
    }
    Ok(expr_as_symbol(expr).is_some())
}
