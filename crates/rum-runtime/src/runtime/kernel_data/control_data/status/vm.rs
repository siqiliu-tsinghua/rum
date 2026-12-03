//! Projection completes before the status object's Function return boundary opens.
use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::vm::scope::{Next, Phase};

#[derive(FrameRootTrace)]
pub(in crate::runtime) enum VmStatus {
    Parameters(Expr, Expr, bool),
    Template(MessageNameKey, Vec<Expr>, Vec<(String, Expr)>, bool),
}

impl Session {
    pub(in crate::runtime) fn vm_status_call(
        &mut self,
        status: Expr,
        args: Vec<Expr>,
    ) -> Result<Next, EvalError> {
        match classify_status_object_call(&status, &args) {
            Some(StatusObjectProjection::Pure(value)) => {
                Ok(Next::Eval(value, Phase::FunctionResult))
            }
            Some(StatusObjectProjection::VirtualMessage { property, styled }) => {
                let Some(template) =
                    status_object_property_value(&status, &Expr::string("MessageTemplate"))
                else {
                    let value = self.project_status_function_message(&status, property, styled)?;
                    return Ok(Next::Eval(value, Phase::FunctionResult));
                };
                let params = match failure_message_template_parameter_value(&status) {
                    Some((value, true)) => {
                        return Ok(Next::Eval(
                            value,
                            Phase::Status(Box::new(VmStatus::Parameters(status, template, styled))),
                        ));
                    }
                    Some((value, false)) => failure_message_template_parameters_from_expr(&value),
                    None => FailureMessageTemplateParameters::default(),
                };
                VmStatus::render(self, status, template, params, styled)
            }
            None => Ok(Next::Return(Expr::call(status, args))),
        }
    }
}

impl VmStatus {
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        value: Expr,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Parameters(status, template, styled) => Self::render(
                s,
                status,
                template,
                failure_message_template_parameters_from_expr(&value),
                styled,
            ),
            Self::Template(key, args, named, styled) => Ok(Self::finish(
                Expr::string(s.vm_finish_render_message_text(value, &key, &args, &named)),
                styled,
            )),
        }
    }
    fn render(
        s: &mut Session,
        status: Expr,
        template: Expr,
        params: FailureMessageTemplateParameters,
        styled: bool,
    ) -> Result<Next, EvalError> {
        if let Some(key) = message_name_key_from_expr(&template) {
            if let Some(body) = s
                .message_definitions
                .get(&key)
                .and_then(|d| d.delayed.clone())
            {
                return Ok(Next::Eval(
                    body,
                    Phase::Status(Box::new(Self::Template(
                        key,
                        params.positional,
                        params.named,
                        styled,
                    ))),
                ));
            }
        }
        Ok(Self::finish(
            s.finish_failure_message_from_template(status, template, params)?,
            styled,
        ))
    }
    fn finish(value: Expr, styled: bool) -> Next {
        Next::Eval(
            if styled {
                styled_message_expr(value)
            } else {
                value
            },
            Phase::FunctionResult,
        )
    }
    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(1, size_of::<Self>());
        if let Self::Template(key, args, named, _) = self {
            v.visit_vm_capacity(
                key.tag.capacity() + named.iter().map(|(s, _)| s.capacity()).sum::<usize>(),
                1,
            );
            crate::runtime::vm::scope::visit_vec(v, args);
            crate::runtime::vm::scope::visit_vec(v, named);
        }
    }
}
