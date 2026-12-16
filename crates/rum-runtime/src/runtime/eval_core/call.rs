use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor, SlotWitness, slot_witness};
use crate::runtime::profiling::logical::pause_call_stage_at_finish;
use crate::runtime::suspension::{ContinueToken, TypedAction, TypedFrame};
use std::sync::Arc;

#[derive(Clone, FrameRootTrace)]
pub(in crate::runtime) struct SuspendedUnevaluatedRestorePlan {
    prepared_args: SharedArgs,
    wrappers: Arc<[(usize, Expr)]>,
}

impl SuspendedUnevaluatedRestorePlan {
    pub(in crate::runtime) fn freeze(args: SharedArgs, wrappers: Arc<[(usize, Expr)]>) -> Self {
        Self {
            prepared_args: args,
            wrappers,
        }
    }
}

#[cold]
#[inline(never)]
fn suspend_call_stage_with_boundary(
    session: &mut Session,
    evaluated_head: SharedExpr,
    plan: CallDispatchPlan,
    state: CallDispatchState,
    stage_index: usize,
    unevaluated_restore: Option<Box<UnevaluatedRestorePlan>>,
    witness: SlotWitness<Option<Expr>>,
    request: crate::runtime::RuntimeInputRequest,
) -> Result<Expr, EvalError> {
    witness.suspend(
        session,
        request,
        ResumeCallWithDispatchPlanSuspensionFrame::freeze((
            evaluated_head,
            plan,
            state,
            stage_index,
            unevaluated_restore,
        )),
    )
}

#[cold]
#[inline(never)]
fn suspend_resumed_call_stage_with_boundary(
    session: &mut Session,
    evaluated_head: SharedExpr,
    plan: SuspendedCallDispatchPlan,
    state: CallDispatchState,
    stage_index: usize,
    unevaluated_restore: Option<SuspendedUnevaluatedRestorePlan>,
    witness: SlotWitness<Option<Expr>>,
    request: crate::runtime::RuntimeInputRequest,
) -> Result<Expr, EvalError> {
    witness.suspend(
        session,
        request,
        ResumeSuspendedCallWithDispatchPlanSuspensionFrame::freeze((
            evaluated_head,
            plan,
            state,
            stage_index,
            unevaluated_restore,
        )),
    )
}

impl Session {
    // Prepared definitions and active patterns can enter after head evaluation.
    // The caller supplies the captured dispatch plan and argument state.
    pub(in crate::runtime) fn resume_call_with_dispatch_plan(
        &mut self,
        evaluated_head: impl Into<SharedExpr>,
        plan: CallDispatchPlan,
        state: CallDispatchState,
        mut stage_index: usize,
        unevaluated_restore: Option<Box<UnevaluatedRestorePlan>>,
    ) -> Result<Expr, EvalError> {
        let evaluated_head = evaluated_head.into();
        loop {
            if stage_index >= plan.len() {
                let final_args = match unevaluated_restore {
                    Some(restore) => {
                        let mut restored_args = restore.prepared_args.into_vec();
                        for (position, wrapper) in restore.wrappers {
                            restored_args[position] = wrapper;
                        }
                        self.normalize_call_args_shared(
                            evaluated_head.as_ref(),
                            SharedArgs::new(restored_args),
                            plan.attributes,
                        )
                    }
                    None => state.into_final_shared_args(),
                };
                return Ok(Expr::call_shared(evaluated_head, final_args));
            }

            let stage = plan.stage(stage_index);
            if stage == CallDispatchStage::PrepareArguments {
                stage_index += 1;
                continue;
            }

            let runtime_profile_stage =
                runtime_path_timing_start_adopted(self, stage.profile_name());
            let produced = self.run_call_dispatch_stage(
                stage,
                evaluated_head.as_ref(),
                plan.attributes,
                plan.builtin_spec,
                &state,
            );
            let witness = slot_witness(&produced);
            record_profile_runtime_path_timing_adopted_defer_pause(
                self,
                runtime_profile_stage,
                &produced,
            );
            return match produced {
                Ok(value) => match value {
                    Some(value) => Ok(value),
                    None => {
                        stage_index += 1;
                        continue;
                    }
                },
                Err(EvalError::InputRequired { request }) => {
                    let failed = suspend_call_stage_with_boundary(
                        self,
                        evaluated_head,
                        plan,
                        state,
                        stage_index,
                        unevaluated_restore,
                        witness,
                        request,
                    );
                    pause_call_stage_at_finish(self, stage.profile_name());
                    failed
                }
                Err(error) => Err(error),
            };
        }
    }

    pub(in crate::runtime) fn resume_suspended_call_with_dispatch_plan(
        &mut self,
        evaluated_head: SharedExpr,
        plan: SuspendedCallDispatchPlan,
        state: CallDispatchState,
        mut stage_index: usize,
        unevaluated_restore: Option<SuspendedUnevaluatedRestorePlan>,
    ) -> Result<Expr, EvalError> {
        loop {
            if stage_index >= plan.len() {
                let terminal_restore = unevaluated_restore;
                let final_args = match terminal_restore {
                    Some(restore) => {
                        let mut restored_args = restore.prepared_args.into_vec();
                        for (position, wrapper) in restore.wrappers.iter() {
                            restored_args[*position] = wrapper.clone();
                        }
                        self.normalize_call_args_shared(
                            evaluated_head.as_ref(),
                            SharedArgs::new(restored_args),
                            plan.attributes,
                        )
                    }
                    None => state.into_final_shared_args(),
                };
                return Ok(Expr::call_shared(evaluated_head, final_args));
            }

            let stage = plan.stage(stage_index);
            if stage == CallDispatchStage::PrepareArguments {
                stage_index += 1;
                continue;
            }

            let runtime_profile_stage =
                runtime_path_timing_start_adopted(self, stage.profile_name());
            let produced = self.run_call_dispatch_stage(
                stage,
                evaluated_head.as_ref(),
                plan.attributes,
                plan.builtin_spec,
                &state,
            );
            let witness = slot_witness(&produced);
            record_profile_runtime_path_timing_adopted_defer_pause(
                self,
                runtime_profile_stage,
                &produced,
            );
            return match produced {
                Ok(value) => match value {
                    Some(value) => Ok(value),
                    None => {
                        stage_index += 1;
                        continue;
                    }
                },
                Err(EvalError::InputRequired { request }) => {
                    let failed = suspend_resumed_call_stage_with_boundary(
                        self,
                        evaluated_head,
                        plan,
                        state,
                        stage_index,
                        unevaluated_restore,
                        witness,
                        request,
                    );
                    pause_call_stage_at_finish(self, stage.profile_name());
                    failed
                }
                Err(error) => Err(error),
            };
        }
    }

    fn resume_suspended_call_dispatch_frame(
        &mut self,
        evaluated_head: SharedExpr,
        plan: SuspendedCallDispatchPlan,
        state: CallDispatchState,
        stage_index: usize,
        unevaluated_restore: Option<SuspendedUnevaluatedRestorePlan>,
        outcome: Result<Option<Expr>, EvalError>,
    ) -> Result<Expr, EvalError> {
        match outcome? {
            Some(result) => Ok(result),
            None => self.resume_suspended_call_with_dispatch_plan(
                evaluated_head,
                plan,
                state,
                stage_index + 1,
                unevaluated_restore,
            ),
        }
    }
}

#[cfg(test)]
const _: fn() = || {
    fn assert_traces<T: FrameRootTrace>() {}
    assert_traces::<SuspendedUnevaluatedRestorePlan>();
};

impl CallDispatchStage {
    fn profile_name(self) -> &'static str {
        match self {
            CallDispatchStage::SpecialForm => "call.stage.special_form",
            CallDispatchStage::PrepareArguments => "call.stage.prepare_arguments",
            CallDispatchStage::Listable => "call.stage.listable",
            CallDispatchStage::UpValues => "call.stage.up_values",
            CallDispatchStage::DownValues => "call.stage.down_values",
            CallDispatchStage::SubValues => "call.stage.sub_values",
            CallDispatchStage::OrdinaryBuiltin => "call.stage.ordinary_builtin",
            CallDispatchStage::Function => "call.stage.function",
        }
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ResumeCallWithDispatchPlanSuspensionFrame {
    pub(super) evaluated_head: rum_core::SharedExpr,
    pub(super) plan: crate::runtime::session::session_state::SuspendedCallDispatchPlan,
    pub(super) state: crate::runtime::session::session_state::CallDispatchState,
    pub(super) stage_index: usize,
    pub(super) unevaluated_restore:
        std::option::Option<crate::runtime::eval_core::call::SuspendedUnevaluatedRestorePlan>,
}

impl ResumeCallWithDispatchPlanSuspensionFrame {
    #[cold]
    #[inline(never)]
    fn freeze(
        (evaluated_head, plan, state, stage_index, unevaluated_restore): (
            SharedExpr,
            CallDispatchPlan,
            CallDispatchState,
            usize,
            Option<Box<UnevaluatedRestorePlan>>,
        ),
    ) -> Self {
        Self {
            evaluated_head,
            plan: plan.into_suspended(),
            state,
            stage_index,
            unevaluated_restore: unevaluated_restore.map(|p| {
                SuspendedUnevaluatedRestorePlan::freeze(p.prepared_args, p.wrappers.into())
            }),
        }
    }
}

impl TypedFrame for ResumeCallWithDispatchPlanSuspensionFrame {
    type Input = Option<Expr>;
    type Output = Expr;

    fn resume<'resume>(
        self: std::sync::Arc<Self>,
        session: &mut Session,
        outcome: Result<Option<Expr>, EvalError>,
        _token: ContinueToken<'resume, Self>,
    ) -> TypedAction<Expr> {
        #[allow(unused_mut)]
        let mut evaluated_head = self.evaluated_head.clone();
        #[allow(unused_mut)]
        let mut plan = self.plan.clone();
        #[allow(unused_mut)]
        let mut state = self.state.clone();
        #[allow(unused_mut)]
        let mut stage_index = self.stage_index.clone();
        #[allow(unused_mut)]
        let mut unevaluated_restore = self.unevaluated_restore.clone();
        let resumed = session.resume_suspended_call_dispatch_frame(
            evaluated_head,
            plan,
            state,
            stage_index,
            unevaluated_restore,
            outcome,
        );
        TypedAction::complete(resumed)
    }
}

#[derive(rum_derive::FrameRootTrace, rum_derive::PureFrameAbandon)]
struct ResumeSuspendedCallWithDispatchPlanSuspensionFrame {
    pub(super) evaluated_head: rum_core::SharedExpr,
    pub(super) plan: crate::runtime::session::session_state::SuspendedCallDispatchPlan,
    pub(super) state: crate::runtime::session::session_state::CallDispatchState,
    pub(super) stage_index: usize,
    pub(super) unevaluated_restore:
        std::option::Option<crate::runtime::eval_core::call::SuspendedUnevaluatedRestorePlan>,
}

impl ResumeSuspendedCallWithDispatchPlanSuspensionFrame {
    #[cold]
    #[inline(never)]
    fn freeze(
        (evaluated_head, plan, state, stage_index, unevaluated_restore): (
            SharedExpr,
            SuspendedCallDispatchPlan,
            CallDispatchState,
            usize,
            Option<SuspendedUnevaluatedRestorePlan>,
        ),
    ) -> Self {
        Self {
            evaluated_head,
            plan,
            state,
            stage_index,
            unevaluated_restore,
        }
    }
}

impl TypedFrame for ResumeSuspendedCallWithDispatchPlanSuspensionFrame {
    type Input = Option<Expr>;
    type Output = Expr;

    fn resume<'resume>(
        self: std::sync::Arc<Self>,
        session: &mut Session,
        outcome: Result<Option<Expr>, EvalError>,
        _token: ContinueToken<'resume, Self>,
    ) -> TypedAction<Expr> {
        #[allow(unused_mut)]
        let mut evaluated_head = self.evaluated_head.clone();
        #[allow(unused_mut)]
        let mut plan = self.plan.clone();
        #[allow(unused_mut)]
        let mut state = self.state.clone();
        #[allow(unused_mut)]
        let mut stage_index = self.stage_index.clone();
        #[allow(unused_mut)]
        let mut unevaluated_restore = self.unevaluated_restore.clone();
        let resumed = session.resume_suspended_call_dispatch_frame(
            evaluated_head,
            plan,
            state,
            stage_index,
            unevaluated_restore,
            outcome,
        );
        TypedAction::complete(resumed)
    }
}
