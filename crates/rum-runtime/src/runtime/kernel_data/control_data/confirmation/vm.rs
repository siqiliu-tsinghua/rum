//! Confirmation keeps its lexical tag, message mark and optional information
//! evaluation across the guest return.
use super::*;
use crate::runtime::vm::scope::{Next, Phase};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum VmConfirmation {
    Enclose(Option<Expr>, Option<Expr>, Option<Expr>),
    Match(Option<Expr>, EvalError),
    Value(SharedArgs),
    Predicate(SharedArgs),
    PredicateResult(SharedArgs, Expr),
    Assert(SharedArgs),
    FailureInfo(SharedArgs, bool),
    Quiet(SharedArgs, SuspendedConfirmQuietSelectors, OutputMark),
    Info(Expr, Expr, Expr, Option<RuntimeMessage>),
}

impl Session {
    pub(in crate::runtime) fn vm_confirm_start(
        &mut self,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Next, EvalError> {
        let phase = match name.name() {
            "Enclose" if (1..=3).contains(&args.len()) => {
                let form = args.get(2).cloned();
                let tag = form
                    .is_none()
                    .then(|| fresh_internal_enclose_tag_expr(self));
                let body = tag.as_ref().map_or_else(
                    || args[0].clone(),
                    |tag| rewrite_untagged_confirms(args[0].clone(), tag),
                );
                return Ok(Next::Eval(
                    body,
                    Phase::Confirmation(Box::new(VmConfirmation::Enclose(
                        args.get(1).cloned(),
                        form,
                        tag,
                    ))),
                ));
            }
            "ConfirmBy" if (2..=4).contains(&args.len()) => VmConfirmation::Predicate(args.clone()),
            "ConfirmAssert" if (1..=3).contains(&args.len()) => {
                VmConfirmation::Assert(args.clone())
            }
            "Confirm" if (1..=3).contains(&args.len()) => VmConfirmation::Value(args.clone()),
            "ConfirmQuiet" if (1..=4).contains(&args.len()) => {
                let selectors = match normalize_confirm_quiet_selectors(args.get(1)) {
                    Ok(s) => SuspendedConfirmQuietSelectors::freeze(s),
                    Err(e) => {
                        return Ok(Next::Return(self.invalid_call_with_arg_form(
                            name.name(),
                            args,
                            e.message(),
                        )));
                    }
                };
                VmConfirmation::Quiet(args.clone(), selectors, self.output_mark())
            }
            _ => {
                return Ok(Next::Return(self.invalid_call_with_arg_range(
                    name.name(),
                    args,
                    if name.is_system_name("ConfirmBy") {
                        2
                    } else {
                        1
                    },
                    if matches!(name.name(), "ConfirmQuiet" | "ConfirmBy") {
                        4
                    } else {
                        3
                    },
                )));
            }
        };
        Ok(Next::Eval(
            args[0].clone(),
            Phase::Confirmation(Box::new(phase)),
        ))
    }
}

impl VmConfirmation {
    pub(in crate::runtime) fn retirement_mark(&self) -> Option<OutputMark> {
        if let Self::Quiet(_, _, mark) = self {
            Some(*mark)
        } else {
            None
        }
    }
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Enclose(handler, form, lexical) => match result {
                Err(EvalError::Thrown {
                    value,
                    tag,
                    explicit_tag,
                }) if is_failure_expr(&value) => {
                    let test = if let Some(lexical) = lexical {
                        system_expr(if tag == lexical { "True" } else { "False" })
                    } else if let Some(form) = form {
                        crate::runtime::vm::scope::pattern(s, &form, &tag)?.0
                    } else {
                        system_expr("False")
                    };
                    Ok(Next::Eval(
                        test,
                        Phase::Confirmation(Box::new(Self::Match(
                            handler,
                            EvalError::Thrown {
                                value,
                                tag,
                                explicit_tag,
                            },
                        ))),
                    ))
                }
                other => other.map(Next::Return),
            },
            Self::Match(handler, e) => {
                if !is_system_symbol_name(&result?, "True") {
                    return Err(e);
                }
                let EvalError::Thrown { value, .. } = e else {
                    return Err(e);
                };
                match handler {
                    None => Ok(Next::Return(value)),
                    Some(Expr::Atom(Atom::String(prop))) => {
                        s.failure_property_value(&value, &prop).map(Next::Return)
                    }
                    Some(f) => Ok(Next::Eval(Expr::call(f, vec![value]), Phase::Tail)),
                }
            }
            Self::Predicate(args) => {
                let value = result?;
                Ok(Next::Eval(
                    Expr::call(args[1].clone(), vec![value.clone()]),
                    Phase::Confirmation(Box::new(Self::PredicateResult(args, value))),
                ))
            }
            Self::PredicateResult(args, value) => {
                if is_system_symbol_name(&result?, "True") {
                    return Ok(Next::Return(value));
                }
                Self::predicate_failure(args, true)
            }
            Self::Assert(args) => {
                if is_system_symbol_name(&result?, "True") {
                    return Ok(Next::Return(system_expr("Null")));
                }
                Self::predicate_failure(args, false)
            }
            Self::FailureInfo(args, by) => Self::finish_predicate(&args, by, Some(result?)),
            Self::Value(args) => {
                let value = result?;
                if !is_confirmation_failure_like(&value) {
                    return Ok(Next::Return(value));
                }
                Self::failure(s, &args, 1, value, None)
            }
            Self::Quiet(args, selectors, mark) => {
                let Some(message) =
                    confirm_quiet_matched_message(s.messages.after(mark), selectors.view())
                else {
                    return result.map(Next::Return);
                };
                suppress_confirm_quiet_messages(s, mark, selectors.view());
                Self::failure(s, &args, 2, system_expr("Null"), Some(message))
            }
            Self::Info(raw, value, tag, message) => {
                Self::finish(s, raw, value, tag, message, Some(result?))
            }
        }
    }
    fn predicate_failure(args: SharedArgs, by: bool) -> Result<Next, EvalError> {
        if let Some(info) = args
            .get(1 + usize::from(by))
            .filter(|e| !is_internal_confirmation_auto_info(e))
        {
            return Ok(Next::Eval(
                info.clone(),
                Phase::Confirmation(Box::new(Self::FailureInfo(args, by))),
            ));
        }
        Self::finish_predicate(&args, by, None)
    }

    fn finish_predicate(
        args: &SharedArgs,
        by: bool,
        info: Option<Expr>,
    ) -> Result<Next, EvalError> {
        let value = if by {
            build_confirm_by_failure(args[0].clone(), args[1].clone(), info)
        } else {
            build_confirm_assert_failure(args[0].clone(), info)
        };
        Err(EvalError::Thrown {
            value,
            tag: confirmation_tag_from_args(args, 2 + usize::from(by)),
            explicit_tag: true,
        })
    }
    fn failure(
        s: &mut Session,
        args: &SharedArgs,
        index: usize,
        value: Expr,
        message: Option<RuntimeMessage>,
    ) -> Result<Next, EvalError> {
        let raw = args[0].clone();
        let tag = confirmation_tag_from_args(args, index + 1);
        if let Some(info) = args
            .get(index)
            .filter(|e| !is_internal_confirmation_auto_info(e))
        {
            Ok(Next::Eval(
                info.clone(),
                Phase::Confirmation(Box::new(Self::Info(raw, value, tag, message))),
            ))
        } else {
            Self::finish(s, raw, value, tag, message, None)
        }
    }
    fn finish(
        s: &mut Session,
        raw: Expr,
        value: Expr,
        tag: Expr,
        message: Option<RuntimeMessage>,
        info: Option<Expr>,
    ) -> Result<Next, EvalError> {
        if let Some(message) = message {
            return Err(EvalError::Thrown {
                value: build_confirm_quiet_failure(raw, info, message),
                tag,
                explicit_tag: true,
            });
        }
        s.finish_confirm_failure(raw, value, info, tag)
            .map(Next::Return)
    }
}

impl VmConfirmation {
    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Quiet(_, SuspendedConfirmQuietSelectors::Exact(items), _) => {
                crate::runtime::vm::scope::visit_selectors(v, items, items.len())
            }
            Self::Info(_, _, _, Some(m)) => v.visit_vm_capacity(
                m.text.capacity() + m.symbol.capacity() + m.tag.capacity(),
                1,
            ),
            _ => (),
        }
    }
}
