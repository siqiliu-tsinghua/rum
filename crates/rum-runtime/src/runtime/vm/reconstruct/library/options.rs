//! The installed terminal option consumers already validate their operands
//! before *tail-returning* an option read. During that short validation
//! call the expression return is either a final value or the exact guest
//! operand paired with a cursor. The pair moves into Library before issue.
use super::*;
use crate::runtime::is_system_symbol_name;
use crate::runtime::vm::Mode;

pub(in crate::runtime::vm) struct Plan {
    name: Symbol,
    heads: Option<bool>,
    request: Option<Box<dyn Cursor>>,
}

struct Validation<'a>(&'a mut Session);

impl Drop for Validation<'_> {
    fn drop(&mut self) {
        if let Mode::Vm(control) = &mut self.0.engine.mode {
            control.option_plan = None;
        }
    }
}

impl Session {
    fn option_plan(&mut self) -> Option<&mut Plan> {
        match &mut self.engine.mode {
            Mode::Vm(control) => control.option_plan.as_deref_mut(),
            _ => None,
        }
    }

    pub(in crate::runtime) fn vm_validating_options(&mut self, name: &str) -> bool {
        self.option_plan()
            .is_some_and(|plan| plan.name.is_system_name(name) && plan.request.is_none())
    }

    pub(in crate::runtime) fn vm_planned_heads(&mut self, name: &str) -> Option<bool> {
        self.option_plan()
            .filter(|plan| plan.name.is_system_name(name))?
            .heads
            .take()
    }

    pub(in crate::runtime) fn vm_request_option(
        &mut self,
        call: Expr,
        cursor: Box<dyn Cursor>,
    ) -> std::result::Result<Expr, EvalError> {
        let plan = self
            .option_plan()
            .filter(|plan| plan.request.is_none())
            .ok_or_else(|| error("invalid option request slot"))?;
        plan.request = Some(cursor);
        Ok(call)
    }

    pub(in crate::runtime) fn vm_option_step(
        &mut self,
        name: Symbol,
        heads: Option<bool>,
        validate: impl FnOnce(&mut Session) -> std::result::Result<Expr, EvalError>,
    ) -> Result {
        let Mode::Vm(control) = &mut self.engine.mode else {
            return Err(error("option plan requires a VM"));
        };
        if control.option_plan.is_some() {
            return Err(error("nested option validation"));
        }
        control.option_plan = Some(Box::new(Plan {
            name,
            heads,
            request: None,
        }));
        let guard = Validation(self);
        let value = validate(guard.0)?;
        let plan = guard
            .0
            .option_plan()
            .ok_or_else(|| error("lost option plan"))?;
        Ok(match plan.request.take() {
            Some(cursor) => Next::Call(value, cursor),
            None => Next::Done(value),
        })
    }
}

fn validated(s: &mut Session, name: Symbol, args: SharedArgs, heads: Option<bool>) -> Result {
    let (spec, _) = s
        .vm_build_spec(name)?
        .ok_or_else(|| error("missing option binding"))?;
    let handler = spec
        .handler
        .ok_or_else(|| error("missing option validator"))?;
    s.vm_option_step(name, heads, |s| s.invoke_vm_handler(handler, name, &args))
}

pub(super) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> Result {
    // Depth reads Heads before checking arity, Level checks it first.
    if name.is_system_name("Depth")
        || (name.is_system_name("Level") && (2..=4).contains(&args.len()))
    {
        let include = match s.raw_option_value_for_symbol(None, &name, "Heads") {
            Some((body, true)) => return Ok(Next::Call(body, Box::new(Heads { name, args }))),
            Some((value, false)) => is_system_symbol_name(&value, "True"),
            None => false,
        };
        return validated(s, name, args, Some(include));
    }
    validated(s, name, args, None)
}

#[derive(rum_derive::FrameRootTrace)]
struct Heads {
    name: Symbol,
    args: SharedArgs,
}

impl Cursor for Heads {
    fn advance(self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> Result {
        let answer = answer.ok_or_else(|| error("missing Heads answer"))?;
        let include = is_system_symbol_name(&answer, "True");
        validated(s, self.name, self.args, Some(include))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}

#[cfg(test)]
mod tests;
