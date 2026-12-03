//! Character projections and parsed expressions enter the same feedback frame.
use super::*;
use crate::vm_cursors::batch::{Plan, collect};
use rum_core::SharedArgs;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Wrap(Expr);
impl Cursor for Wrap {
    fn advance(self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        let value =
            answer.ok_or_else(|| EvalError::VmError("missing parsed expression result".into()))?;
        Ok(Next::Tail(Expr::call(self.0, vec![value])))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let head = system_expr(n);
    match n {
        "StringApply" => {
            if let [operator, input] = args.as_ref() {
                let (values, list_output) = if let Some(value) = expr_as_string(input) {
                    (vec![value.to_owned()], false)
                } else if let Some(values) = expr_as_string_list(input) {
                    (values, true)
                } else {
                    return eval_string_apply(s, &head, &args).map(Next::Done);
                };
                return Ok(collect(StringApplyEvalState {
                    head,
                    operator: operator.clone(),
                    values,
                    list_output,
                }));
            }
            eval_string_apply(s, &head, &args).map(Next::Done)
        }
        "ToExpression" => {
            if !(1..=3).contains(&args.len())
                || args.get(1).is_some_and(|e| {
                    !(is_system_symbol_name(e, "InputForm")
                        || is_system_symbol_name(e, "StandardForm"))
                })
            {
                return eval_to_expression(s, &head, &args).map(Next::Done);
            }
            let Some(source) = expr_as_string(&args[0]) else {
                return Ok(Next::Done(Expr::call_with_shared_args(head, args)));
            };
            let expr = s.lower_syntax_expr(&parse_expr(source)?)?;
            Ok(match args.get(2) {
                Some(f) => Next::Call(expr, Box::new(Wrap(f.clone()))),
                None => Next::Tail(expr),
            })
        }
        "Uncompress" => encoding::vm_uncompress(s, args),
        _ => Err(EvalError::VmError(format!(
            "unsupported text cursor {name}"
        ))),
    }
}
impl Plan for StringApplyEvalState {
    fn call(&self, index: usize) -> Option<Expr> {
        let chars = self
            .values
            .get(index)?
            .chars()
            .map(|ch| Expr::string(ch.to_string()))
            .collect();
        Some(Expr::call(self.operator.clone(), vec![list_expr(chars)]))
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        let mut outputs = Vec::with_capacity(answers.len());
        for (index, value) in answers.into_iter().enumerate() {
            push_string_apply_output(&self, index, &mut outputs, value)
        }
        if self.list_output {
            Ok(Next::Done(list_expr(outputs)))
        } else {
            outputs
                .pop()
                .map(Next::Done)
                .ok_or_else(|| EvalError::VmError("missing StringApply result".into()))
        }
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.values.capacity(), size_of::<String>());
        v.visit_vm_capacity(self.values.iter().map(String::capacity).sum(), 1);
    }
}

pub(super) fn strict_option_value(options: &[Expr]) -> Option<bool> {
    options.iter().try_fold(false, |_, option| {
        let (name, value) = string_option_rule(option)?;
        if name == "Strict" {
            bool_option_value(value)
        } else {
            None
        }
    })
}
