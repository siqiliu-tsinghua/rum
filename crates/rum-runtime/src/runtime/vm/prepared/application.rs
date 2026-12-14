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
                let spec = s.builtin_dispatch_spec_for_symbol(name);
                let state = s.engine.state(descriptor(name), spec);
                // A rewrite operator merely constructs a new call to the
                // very same head. A live special-form extension receives
                // that call via its own ABI, never a canonical instruction.
                // The application stamp pins it across the operand too.
                let extension_wrapper = name.identity().is_none()
                    && state == State::Replaced
                    && s.engine.extension_epoch(*name).is_some()
                    && spec.is_some_and(|spec| spec.dispatch == BuiltinDispatch::SpecialForm)
                    && crate::runtime::is_rewrite_operator_wrapper(head);
                if (name.identity().is_some() || matches!(state, State::Replaced | State::Dynamic))
                    && !extension_wrapper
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
    /// Shared by the held-pattern parent and the association definition
    /// reader. The former plans after the children, the latter retains its
    /// pre-operand plan, including the unconsumed Unevaluated alternative.
    pub(in crate::runtime::vm) fn resume_prepared(
        &mut self,
        s: &mut Session,
        call: Expr,
        captured: Option<Box<Application>>,
        enclosing: usize,
        profile: &mut super::super::profile::Active,
    ) -> Result<(), EvalError> {
        let Expr::Call { head, args } = &call else {
            return Err(error("invalid prepared call"));
        };
        if let Some(&name) = expr_as_symbol(head).filter(|n| n.is_system()) {
            if let Some(app) = &captured {
                app.check(s)?;
            }
            if s.builtin_dispatch_spec_for_symbol(&name)
                .is_some_and(|spec| spec.dispatch == BuiltinDispatch::SpecialForm)
            {
                // CallDispatchState::from_prepared has no raw arguments.
                // Special forms consume the raw slot, never the prepared one.
                return self.push_expression(
                    s,
                    Expr::call(head.as_ref().clone(), Vec::new()),
                    false,
                );
            }
            if s.engine.extension_epoch(name).is_some()
                || s.vm_witness_admitted(name)
                || super::super::routes::descriptor(&name).is_some_and(|d| d.issue.is_some())
            {
                return self.dispatch_prepared(s, name, args.clone(), enclosing, profile);
            }
            if name.is_system_name("Default") && name.identity().is_none() {
                return self.scan_definitions(s, head.as_ref().clone(), args.clone());
            }
            s.vm_build_spec(name)?;
            let restore = captured.and_then(|app| app.restore);
            return self.build(
                s,
                name,
                s.attribute_set_for_symbol(&name),
                args.clone(),
                restore,
                profile,
            );
        }
        let app = match captured {
            Some(app) => app,
            None => Box::new(Application::capture(
                s,
                head,
                #[cfg(test)]
                None,
            )?),
        };
        self.prepared_application(s, app, call, profile)
    }

    pub(in crate::runtime::vm) fn prepared_application(
        &mut self,
        s: &mut Session,
        app: Box<Application>,
        call: Expr,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        app.check(s)?;
        let Expr::Call { head, args } = &call else {
            return Err(error("invalid prepared application"));
        };
        match self.listable(s, head, args, app.attrs, profile)? {
            ThreadingDispatch::Threaded(expr) => return self.push_expression(s, expr, false),
            ThreadingDispatch::Mismatch => {
                self.values.push(call);
                return Ok(());
            }
            ThreadingDispatch::NotApplicable => (),
        }
        let direct = expr_as_symbol(head);
        if let Some(&name) = direct {
            if self.scoped_options_call(s, name, args, profile)? {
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
