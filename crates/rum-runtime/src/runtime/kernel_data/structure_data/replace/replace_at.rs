use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};

#[derive(Clone, FrameRootTrace)]
struct SuspendedReplaceAtPaths {
    expr: Expr,
    paths: FrozenReplaceSequence<Vec<isize>>,
    rule_plan: RewriteRulePlan,
    index: usize,
}

impl Session {
    pub(in crate::runtime) fn eval_replace_at(
        &mut self,
        _head: &Expr,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        match args.as_ref() {
            [rules_expr, position_spec] => Ok(replace_at_operator_form(
                rules_expr.clone(),
                position_spec.clone(),
            )),
            [target_expr, rules_expr, position_spec] => {
                let target_result = self.evaluate(target_expr.clone());
                let target = match target_result {
                    Ok(value) => value,
                    Err(EvalError::InputRequired { request }) => {
                        let args = args.clone();
                        crate::resume_or_suspend!(insert self, EvalReplaceAtSuspensionFrame { args });
                        crate::resume_or_suspend!(insert self, ContinueReplaceAtSetupFrame);
                        return Err(EvalError::InputRequired { request });
                    }
                    Err(error) => return Err(error),
                };

                self.resume_replace_at_after_target(
                    target,
                    rules_expr.clone(),
                    position_spec.clone(),
                    args.as_ref().to_vec(),
                )
            }
            _ => Ok(self.invalid_call_with_arg_range("ReplaceAt", args, 2, 3)),
        }
    }
    fn resume_replace_at_after_target(
        &mut self,
        target: Expr,
        rules_expr: Expr,
        position_spec: Expr,
        call_args: Vec<Expr>,
    ) -> Result<Expr, EvalError> {
        let positions_result = self.evaluate(position_spec);
        match positions_result {
            Ok(resolved_positions) => {
                self.finish_replace_at_positions(target, rules_expr, call_args, resolved_positions)
            }
            Err(EvalError::InputRequired { request }) => {
                let call_args = SharedArgs::new(call_args);
                crate::resume_or_suspend!(insert self, ResumeReplaceAtAfterTargetSuspensionFrame { target, rules_expr, call_args });
                crate::resume_or_suspend!(insert self, ContinueReplaceAtSetupFrame);
                Err(EvalError::InputRequired { request })
            }
            Err(error) => Err(error),
        }
    }

    fn finish_replace_at_positions(
        &mut self,
        target: Expr,
        rules_expr: Expr,
        call_args: Vec<Expr>,
        resolved_positions: Expr,
    ) -> Result<Expr, EvalError> {
        let Some(paths) = self.replace_at_positions(&target, &resolved_positions)? else {
            return Ok(self.invalid_call_with_arg_form(
                "ReplaceAt",
                &call_args,
                "expected an exact part specification or list of exact part specifications as the third argument",
            ));
        };
        self.resume_replace_at_after_positions(target, rules_expr, paths, call_args)
    }

    fn resume_replace_at_after_positions(
        &mut self,
        target: Expr,
        rules_expr: Expr,
        paths: Vec<Vec<isize>>,
        call_args: Vec<Expr>,
    ) -> Result<Expr, EvalError> {
        self.drive_rewrite_rule_exprs_owned(
            rules_expr,
            RewriteRuleExprContinuation::ReplaceAt {
                target,
                paths,
                call_args,
            },
        )
    }

    pub(in crate::runtime) fn resume_replace_at_after_rule_exprs(
        &mut self,
        target: Expr,
        paths: Vec<Vec<isize>>,
        normalized_rule_exprs: Option<Vec<Expr>>,
        call_args: Vec<Expr>,
    ) -> Result<Expr, EvalError> {
        let Some(rule_exprs) = normalized_rule_exprs else {
            return Ok(self.invalid_call_with_arg_form(
                "ReplaceAt",
                &call_args,
                "expected a rule or list of rules as the second argument",
            ));
        };

        let rules = self
            .compile_rewrite_rules_from_normalized_exprs(rule_exprs)
            .expect("normalized rewrite rule expressions should recompile");
        let rule_plan = Self::shared_rewrite_rule_plan(rules);

        let mut expr = target;
        let mut index = 0;
        let result = self.apply_replace_at_paths(&mut expr, &paths, &rule_plan, &mut index);
        crate::resume_or_suspend!(
            self, result,
            ok(()) => Ok(expr),
            suspend => ReplaceAtPathsOwnedSuspensionFrame {
                state: SuspendedReplaceAtPaths {
                    expr,
                    paths: FrozenReplaceSequence::freeze(paths),
                    rule_plan,
                    index,
                }
            }
        )
    }

    // The index names the pending path until its rule scan (including any
    // guard) completes. Only suspension freezes the vector of paths.
    fn apply_replace_at_paths(
        &mut self,
        expr: &mut Expr,
        paths: &[Vec<isize>],
        rule_plan: &RewriteRulePlan,
        index: &mut usize,
    ) -> Result<(), EvalError> {
        while let Some(path) = paths.get(*index) {
            if let Some(part) = self.replace_at_part(expr, path)? {
                if let Some(replaced) = self.apply_rewrite_rule_plan_once(
                    part,
                    rule_plan.clone(),
                    RuleApplicationSource::ReplaceAt,
                )? {
                    let owner = std::mem::replace(expr, Expr::small_integer(0));
                    *expr = self.store_replace_at_part(owner, path, replaced)?;
                }
            }
            *index += 1;
        }
        Ok(())
    }

    fn resume_suspended_replace_at_paths(
        &mut self,
        mut state: SuspendedReplaceAtPaths,
        replaced: Option<Expr>,
    ) -> Result<Expr, EvalError> {
        let paths = state.paths.as_slice();
        if let Some(replaced) = replaced {
            let path = paths
                .get(state.index)
                .ok_or_else(|| EvalError::VmError("missing suspended ReplaceAt path".into()))?;
            state.expr = self.store_replace_at_part(state.expr, path, replaced)?;
        }
        state.index += 1;
        let result =
            self.apply_replace_at_paths(&mut state.expr, paths, &state.rule_plan, &mut state.index);
        crate::resume_or_suspend!(
            self, result,
            ok(()) => Ok(state.expr),
            suspend => ReplaceAtPathsOwnedSuspensionFrame { state }
        )
    }
}

fn replace_at_operator_form(rules_expr: Expr, position_spec: Expr) -> Expr {
    let parameter = Expr::symbol("rum$replaceAtArg");
    Expr::call(
        system_expr("Function"),
        vec![
            parameter.clone(),
            Expr::call(
                system_expr("ReplaceAt"),
                vec![parameter, rules_expr, position_spec],
            ),
        ],
    )
}

#[cfg(test)]
const _: fn() = || {
    fn assert_traces<T: FrameRootTrace>() {}
    assert_traces::<SuspendedReplaceAtPaths>();
};

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct EvalReplaceAtSuspensionFrame {
    args: rum_core::SharedArgs,
}

impl crate::runtime::suspension::SuspensionFrame for EvalReplaceAtSuspensionFrame {
    fn resume(
        self: std::sync::Arc<Self>,
        _session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> crate::runtime::suspension::FrameAction {
        match outcome {
            Ok(result) => {
                crate::runtime::suspension::FrameAction::finalize(PrepareReplaceAtSetupFinalizer {
                    result,
                    target: None,
                    rules_expr: None,
                    args: Some(self.args.clone()),
                    call_args: None,
                    kind: ReplaceAtSetupContinuationKind::Target,
                })
            }
            Err(error) => crate::runtime::suspension::FrameAction::complete(Err(error)),
        }
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ResumeReplaceAtAfterTargetSuspensionFrame {
    target: rum_core::Expr,
    rules_expr: rum_core::Expr,
    call_args: rum_core::SharedArgs,
}

impl crate::runtime::suspension::SuspensionFrame for ResumeReplaceAtAfterTargetSuspensionFrame {
    fn resume(
        self: std::sync::Arc<Self>,
        _session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> crate::runtime::suspension::FrameAction {
        match outcome {
            Ok(result) => {
                crate::runtime::suspension::FrameAction::finalize(PrepareReplaceAtSetupFinalizer {
                    result,
                    target: Some(self.target.clone()),
                    rules_expr: Some(self.rules_expr.clone()),
                    args: None,
                    call_args: Some(self.call_args.clone()),
                    kind: ReplaceAtSetupContinuationKind::Positions,
                })
            }
            Err(error) => crate::runtime::suspension::FrameAction::complete(Err(error)),
        }
    }
}

#[derive(Clone, Copy)]
enum ReplaceAtSetupContinuationKind {
    Target,
    Positions,
}

struct PrepareReplaceAtSetupFinalizer {
    result: Expr,
    target: Option<Expr>,
    rules_expr: Option<Expr>,
    args: Option<SharedArgs>,
    call_args: Option<SharedArgs>,
    kind: ReplaceAtSetupContinuationKind,
}

impl crate::runtime::suspension::PureFrameFinalizer for PrepareReplaceAtSetupFinalizer {
    fn finish(self: Box<Self>) -> Result<Expr, EvalError> {
        let tag = match self.kind {
            ReplaceAtSetupContinuationKind::Target => "InternalContinuationReplaceAtTarget",
            ReplaceAtSetupContinuationKind::Positions => "InternalContinuationReplaceAtPositions",
        };
        Ok(Expr::call(
            system_expr(tag),
            vec![
                self.result,
                self.target.into_continuation_expr(),
                self.rules_expr.into_continuation_expr(),
                self.args.map(SharedArgs::into_vec).into_continuation_expr(),
                self.call_args
                    .map(SharedArgs::into_vec)
                    .into_continuation_expr(),
            ],
        ))
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ContinueReplaceAtSetupFrame;

impl crate::runtime::suspension::SuspensionFrame for ContinueReplaceAtSetupFrame {
    fn resume(
        self: std::sync::Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> crate::runtime::suspension::FrameAction {
        let resumed = outcome.and_then(|payload| {
            let Expr::Call { head, args } = payload else {
                panic!("unexpected ReplaceAt setup continuation payload")
            };
            let mut args = args.into_iter();
            let result = args
                .next()
                .expect("ReplaceAt setup continuation stores its result");
            let target = Option::<Expr>::from_continuation_expr(
                args.next()
                    .expect("ReplaceAt setup continuation stores target"),
            );
            let rules_expr = Option::<Expr>::from_continuation_expr(
                args.next()
                    .expect("ReplaceAt setup continuation stores rules"),
            );
            let original_args = Option::<Vec<Expr>>::from_continuation_expr(
                args.next()
                    .expect("ReplaceAt setup continuation stores original arguments"),
            );
            let call_args = Option::<Vec<Expr>>::from_continuation_expr(
                args.next()
                    .expect("ReplaceAt setup continuation stores call arguments"),
            );
            debug_assert!(args.next().is_none());
            if is_system_symbol_name(&head, "InternalContinuationReplaceAtTarget") {
                let original_args =
                    original_args.expect("ReplaceAt target continuation stores arguments");
                session.resume_replace_at_after_target(
                    result,
                    original_args[1].clone(),
                    original_args[2].clone(),
                    original_args,
                )
            } else if is_system_symbol_name(&head, "InternalContinuationReplaceAtPositions") {
                session.finish_replace_at_positions(
                    target.expect("ReplaceAt positions continuation stores target"),
                    rules_expr.expect("ReplaceAt positions continuation stores rules"),
                    call_args.expect("ReplaceAt positions continuation stores call arguments"),
                    result,
                )
            } else {
                panic!("unexpected ReplaceAt setup continuation tag: {head:?}")
            }
        });
        crate::runtime::suspension::FrameAction::complete(resumed)
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ReplaceAtPathsOwnedSuspensionFrame {
    state: SuspendedReplaceAtPaths,
}

impl crate::runtime::suspension::SuspensionFrame for ReplaceAtPathsOwnedSuspensionFrame {
    fn resume(
        self: std::sync::Arc<Self>,
        session: &mut Session,
        outcome: Result<Expr, EvalError>,
    ) -> crate::runtime::suspension::FrameAction {
        let resumed = outcome.and_then(|result| {
            let replaced = Option::<Expr>::from_continuation_expr(result);
            session.resume_suspended_replace_at_paths(self.state.clone(), replaced)
        });
        crate::runtime::suspension::FrameAction::complete(resumed)
    }
}

mod value;

impl Session {
    pub(in crate::runtime) fn vm_replace_at_operator(rules: Expr, pos: Expr) -> Expr {
        replace_at_operator_form(rules, pos)
    }
}
