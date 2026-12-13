//! Continuation of a resolved head. The raw suffix is in Work::Normalize,
//! answers on the operand stack. A definition scan inherits both the guard
//! and the unconsumed-call restoration alternative; a hit drops them.
use super::*;
use crate::runtime::vm::{bytecode::Stamp, frames::Frame, machine::Machine};
use crate::runtime::{Attribute, ThreadingDispatch};

#[cfg(test)]
mod tests;

#[derive(FrameRootTrace)]
pub(in crate::runtime::vm) struct Application {
    at: Stamp,
    owner: Option<(Symbol, AttributeSet)>,
    pub(super) attrs: AttributeSet,
    pub(in crate::runtime::vm) restore: Option<SharedArgs>,
    #[cfg(test)]
    pub(in crate::runtime::vm) listener: Option<crate::runtime::vm::oracle::Key>,
}

impl Application {
    pub(in crate::runtime::vm) fn capture(
        s: &mut Session,
        head: &Expr,
        #[cfg(test)] listener: Option<crate::runtime::vm::oracle::Key>,
    ) -> Result<Self, EvalError> {
        use crate::runtime::vm::routes::{State, descriptor};
        // Callable parsers recognize System spellings. Neither a generated
        // identity nor a replacement can supply the canonical constructor ABI.
        if let Expr::Call {
            head: constructor, ..
        } = head
        {
            if let Some(name) = expr_as_symbol(constructor).filter(|name| name.is_system()) {
                let state = s
                    .engine
                    .state(descriptor(name), s.builtin_dispatch_spec_for_symbol(name));
                if (name.identity().is_some() || matches!(state, State::Replaced | State::Dynamic))
                    && (crate::runtime::parse_function(head).is_some()
                        || crate::runtime::parse_composition(head).is_some()
                        || crate::runtime::is_callable_operator_wrapper(head)
                        || crate::runtime::is_callable_failsafe_wrapper(head)
                        || crate::runtime::vm::scope::is_status(head)
                        || name.is_system_name("Association"))
                {
                    return Err(error(&format!("invalid callable VM binding for {name}")));
                }
            }
        }
        let plan = s.call_preparation_metadata(head);
        Ok(Self {
            at: Stamp::new(s),
            owner: plan
                .definition_symbol()
                .map(|name| (name, s.attribute_set_for_symbol(&name))),
            attrs: plan.attributes(),
            restore: None,
            #[cfg(test)]
            listener,
        })
    }

    /// After definition lookup a guest symbol (or an inert Derivative)
    /// cannot denote one of the System callable constructors.
    pub(in crate::runtime::vm) fn data_only(&self) -> bool {
        self.owner
            .is_some_and(|(name, _)| !name.is_system() || name.is_system_name("Derivative"))
    }

    pub(in crate::runtime::vm) fn check(&self, s: &Session) -> Result<(), EvalError> {
        if self.at != Stamp::new(s) {
            if let Some((name, mut captured)) = self.owner {
                self.at.check_binding(s, &name)?;
                let mut live = s.attribute_set_for_symbol(&name);
                live.remove(Attribute::Protected);
                captured.remove(Attribute::Protected);
                if live != captured {
                    return Err(error(&format!("stale VM argument preparation for {name}")));
                }
            }
        }
        Ok(())
    }
}

impl Machine {
    pub(in crate::runtime::vm) fn prepared_application(
        &mut self,
        s: &mut Session,
        app: Box<Application>,
        call: Expr,
    ) -> Result<(), EvalError> {
        app.check(s)?;
        let Expr::Call { head, args } = &call else {
            return Err(error("invalid prepared application"));
        };
        match s.dispatch_listable_stage(head, args, app.attrs)? {
            ThreadingDispatch::Threaded(expr) => return self.push_expression(s, expr, false),
            ThreadingDispatch::Mismatch => {
                self.values.push(call);
                return Ok(());
            }
            ThreadingDispatch::NotApplicable => (),
        }
        let direct = expr_as_symbol(head);
        if let Some(&name) = direct {
            if self.scoped_options_call(s, name, args)? {
                return Ok(());
            }
        }
        let definitions = app.owner.and_then(|(name, _)| s.definitions.get(&name));
        let rules = definitions.is_some_and(|d| {
            if direct.is_some() {
                !d.down_values.is_empty()
            } else {
                !d.sub_values.is_empty()
            }
        });
        if rules
            || !app.attrs.contains(Attribute::HoldAllComplete)
                && crate::runtime::vm::guest::may_have_tag(s, args)
        {
            let mut cursor =
                self.definition_cursor(s, head.as_ref().clone(), args.clone(), None)?;
            cursor.application = Some(app);
            self.frames.push(Frame::Reconstruct(cursor));
            return Ok(());
        }
        self.apply_callable(s, *app, call)
    }
}
