//! The only exit which freezes the sequence is InputRequired. At the VM
//! cut evaluate may also signal VmPaused. It must pass straight back to
//! the machine. No expression, reply or native input frame for that stop.
use super::source::Unit;
use quote::quote;

pub(super) const STATE: &str = "R/accounting_mode/continuation.rs";
pub(super) const CONTEXT: &str = "R/accounting_mode/mod.rs";
pub(super) const CONTROL: &str = "S/control_flow.rs";

pub(super) fn entry(control: &Unit) -> Result<(), String> {
    control.driver(
        "eval_accounted_compound_expression",
        quote! {
            pub(crate) fn eval_accounted_compound_expression(
                context: &mut rum_runtime::kernel_api::AccountingContext<'_>,
                _head: &Expr,
                args: &SharedArgs,
            ) -> Result<Expr, EvalError> {
                context.compound_expression(args)
            }
        },
        "Tail companion",
    )
}

pub(super) fn context(context: &Unit) -> Result<(), String> {
    context.driver(
        "AccountingContext<'_>::compound_expression",
        quote! {
            #[doc = " The single pilot's guest-evaluation and continuation boundary."]
            pub fn compound_expression(&mut self, args: &SharedArgs) -> Result<Expr, EvalError> {
                self.compound_from(args, 0)
            }
        },
        "Tail initial cursor",
    )?;
    // This call is terminal only *within* the adapter. It is a Continue
    // at compound_from. Restore the frame's own shadow before the child.
    context.driver(
        "AccountingContext<'_>::evaluate",
        quote! {
            pub fn evaluate(&mut self, expr: Expr) -> Result<Expr, EvalError> {
                self.session.accounting_route.as_mut().expect("armed route")
                    .shadow = Some(self.shadow.clone());
                self.session.evaluate(expr)
            }
        },
        "Boundary arm shadow",
    )
}

pub(super) fn owner(state: &Unit) -> Result<(), String> {
    state.driver(
        "AccountedCompoundFrame",
        quote! {
            #[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
            struct AccountedCompoundFrame {
                args: SharedArgs,
                index: usize,
                shadow: AccountingShadow,
            }
        },
        "sequence payload",
    )?;
    let save = quote! {
        self.shadow.0.suspends.fetch_add(1, Ordering::Relaxed);
        crate::resume_or_suspend!(insert self.session, AccountedCompoundFrame {
            args: args.clone(), index, shadow: self.shadow.clone(),
        });
        return Err(EvalError::InputRequired { request });
    };
    // The retention-triage fix ends each nonfinal success before the next
    // item's guest evaluation; only the final value escapes the loop.
    state.driver(
        "AccountingContext<'_>::compound_from",
        quote! {
            pub(super) fn compound_from(
                &mut self, args: &SharedArgs, start: usize,
            ) -> Result<Expr, EvalError> {
                for index in start..args.len() {
                    match self.evaluate(args[index].clone()) {
                        Ok(value) if index + 1 < args.len() => drop(value),
                        Err(EvalError::InputRequired { request }) => { #save }
                        result => return result,
                    }
                }
                Ok(system_expr("Null"))
            }
        },
        "Continue sequence[index]",
    )?;
    state.driver(
        "AccountedCompoundFrame::resume",
        quote! {
            fn resume(
                self: Arc<Self>, session: &mut Session, outcome: Result<Expr, EvalError>,
            ) -> FrameAction {
                self.shadow.0.resumes.fetch_add(1, Ordering::Relaxed);
                if outcome.is_err() || self.index + 1 >= self.args.len() {
                    return FrameAction::complete(outcome);
                }
                drop(outcome);
                let result = AccountingContext {
                    session, shadow: self.shadow.clone(),
                }.compound_from(&self.args, self.index + 1);
                FrameAction::complete(result)
            }
        },
        "Continue next index",
    )
}
