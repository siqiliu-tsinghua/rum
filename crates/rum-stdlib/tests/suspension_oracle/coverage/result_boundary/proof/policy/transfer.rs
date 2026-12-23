//! The VM and public API are policy boundaries. This covers the code
//! that owns, validates and transfers a stop. No general certificate for
//! code reached by executing an arbitrary guest expression is implied.
use super::Group;

pub(super) const GROUPS: &[Group] = &[
    ("Segment", "R/resolution.rs", "Session::evaluate"),
    ("Segment", "R/vm/machine.rs", "*"),
    // Optional live operands travel with the parked machine. Each helper
    // participates in the same reviewed ownership and transfer policy.
    ("Segment", "R/vm/machine/settled/application.rs", "*"),
    ("Segment", "R/vm/machine/settled/binding.rs", "*"),
    ("Segment", "R/vm/machine/settled/calculation.rs", "*"),
    ("Segment", "R/vm/machine/settled/collection.rs", "*"),
    ("Segment", "R/vm/machine/settled/control.rs", "*"),
    ("Segment", "R/vm/machine/settled/dependencies/guards.rs", "*"),
    ("Segment", "R/vm/machine/settled/dependencies/inputs.rs", "*"),
    ("Segment", "R/vm/machine/settled/dependencies.rs", "*"),
    ("Segment", "R/vm/machine/settled/discard.rs", "*"),
    ("Segment", "R/vm/machine/settled/harvest.rs", "*"),
    ("Segment", "R/vm/machine/settled/mod.rs", "*"),
    ("Segment", "R/vm/machine/settled/normalize.rs", "*"),
    ("Segment", "R/vm/machine/settled/pattern.rs", "*"),
    ("Segment", "R/vm/machine/settled/predicate.rs", "*"),
    ("Segment", "R/vm/machine/settled/producer.rs", "*"),
    ("Segment", "R/vm/machine/settled/projection.rs", "*"),
    ("Segment", "R/vm/machine/settled/release.rs", "*"),
    ("Segment", "R/vm/machine/settled/replacement.rs", "*"),
    ("Segment", "R/vm/machine/settled/replay.rs", "*"),
    ("Segment", "R/vm/machine/settled/scope.rs", "*"),
    ("Segment", "R/vm/machine/settled/structural.rs", "*"),
    ("Segment", "R/vm/machine/settled/traversal.rs", "*"),
    ("Segment", "R/vm/machine/levels.rs", "*"),
    ("Segment", "R/vm/resources.rs", "*"),
    ("Segment", "R/vm/resources/depth.rs", "*"),
    ("Interrupt", "R/vm/pause.rs", "*"),
    ("Transfer", "R/vm/machine/handoff.rs", "*"),
    ("Profile", "R/vm/profile.rs", "*"),
    ("Profile", "R/vm/profile/live.rs", "*"),
    ("Park", "R/vm/boundary.rs", "*"),
    ("Park", "R/suspension/core.rs",
        "SuspensionGeneration SuspendedEvaluation SuspensionSlot SuspensionAccess
         SuspendedEvaluation::new SuspendedEvaluation::front SuspendedEvaluation::take_front
         SuspendedEvaluation::append SuspendedEvaluation::is_empty
         SuspensionSlot::empty SuspensionSlot::as_ref SuspensionSlot::as_mut
         SuspensionSlot::is_none SuspensionSlot::is_some SuspensionSlot::generation SuspensionSlot::install
         SuspensionSlot::take SuspensionSlot::restore_nested SuspensionAccess<'_>::install
         SuspensionAccess<'_>::take_for_resume SuspensionAccess<'_>::take_for_abandon
         Session::suspension_access Session::take_accounted_pending_suspension_for_resume
         Session::take_accounted_pending_suspension_for_abandon Session::begin_vm_pause
         Session::begin_input_suspension Session::enable_pending_profile Session::insert_vm_boundary
         Session::pending_suspension_generation
         Session::park_vm_caller_suffix VmRole"),
    ("Enqueue", "R/suspension/core.rs",
        "DynSuspensionFrame SuspensionFrame PureFrameFinalizer FrameAction FrameAction::complete
         FrameAction::evaluate FrameAction::finalize Session::insert_suspension_frame
         Session::append_value_slot Session::insert_typed_suspension_frame
         Session::insert_typed_erased_frame resume_or_suspend!"),
    ("Enqueue", "R/suspension/core/storage.rs", "*"),
    ("Enqueue", "R/suspension/core/queue.rs", "*"),
    ("Enqueue", "R/suspension/core/profile_queue.rs", "*"),
    ("Codec", "R/suspension/typed.rs", "SlotValue TypedFrame SlotFinalizer"),
    ("Codec", "R/suspension/typed/entry.rs", "*"),
    ("Codec", "R/suspension/typed/adapter.rs", "*"),
    ("Codec", "R/suspension/typed/channel.rs",
        "CodecKey Slot Codec encode decode decode_completion Transport ValueMode
         ValueMode::encode ValueMode::decode Slot::kind_name
         LegacyMode LegacyCodec LegacyMode::encode LegacyMode::decode"),
    ("Codec", "R/suspension/typed/legacy.rs",
        "Option<Expr>::old_encode Option<Expr>::old_decode
         CompiledMatchOutcome::old_encode CompiledMatchOutcome::old_decode"),
    // The guarded direct-default scan receives the match outcome before
    // its fallback consumer can observe an optional expression.
    ("Codec", "R/pattern_matching/outcome.rs", "*"),
    ("Codec", "R/suspension/primitive.rs",
        "Option<Expr>::into_continuation_expr Option<Expr>::from_continuation_expr"),
    ("Codec", "R/suspension/typed/witness.rs",
        "SlotWitness slot_witness SlotWitness<I>::suspend resume_typed_or_suspend!"),
    ("Codec", "R/suspension/typed/action.rs",
        "ErasedFinalizer Action TypedAction TypedAction<O>::complete TypedAction<O>::evaluate
         TypedAction<O>::finalize TypedAction<O>::complete_work
         ResumeStop ResumeStop<O>::failure"),
    ("Codec", "R/suspension/typed/resume_token.rs", "*"),
    ("Derive", "D/lib.rs",
        "derive_frame_root_trace derive_pure_frame_abandon expand_pure_frame_abandon
         expand_frame_root_trace trace_struct trace_enum add_field_type_parameter_bounds
         field_types is_frame_root_trace_bound"),
    ("Wake", "R/vm/mod.rs", "Session::poll_vm_wake"),
    ("Wake", "R/suspension/core.rs",
        "Session::resume_lone_vm Session::finish_completed_resumption Session::resume_suspended_evaluation
         Session::resume_suspended_slot Session::resume_vm_slots"),
    ("Wake", "R/suspension/core/evaluation_context.rs",
        "ResumeContext Queued Queued<P>::map Session::resume_context
         Session::restore_resume_context Session::poll_resumed_native_stack"),
    ("Wake", "R/suspension/core/profile_mode.rs", "*"),
    ("Wake", "R/suspension/core/vm_wake.rs",
        "Session::resume_vm_boundary Session::vm_input_slot Session::resume_vm_with_input
         Session::lone_vm_reply Session::checked_vm_reply Session::disarm_panicked_vm
         SuspendedEvaluation::consume_receiver SuspendedEvaluation::take_lone_vm_frame"),
    ("Wake", "R/suspension/core/vm_resume.rs", "*"),
    ("Fault", "R/suspension/core/fault.rs", "*"),
    ("Retire", "R/session/session_helpers.rs",
        "Session::capture_evaluation_rollback_snapshot Session::restore_evaluation_rollback_snapshot"),
    ("Retire", "R/vm/retirement.rs", "*"),
    ("Abandon", "R/suspension/core.rs",
        "AbandonReason AbandonmentContext AbandonCleanup FrameAbandonAction
         FrameAbandonAction::evaluate_cleanup FrameAbandon
         AbandonmentContext<'_>::restore_memory_limit
         AbandonmentContext<'_>::reason AbandonmentContext<'_>::rollback_public_file
         AbandonmentContext<'a>::vm_fault AbandonmentContext<'_>::restore_vm_trial"),
    ("Abandon", "R/suspension/core/abandon.rs", "*"),
    ("Abandon", "R/session/session_state.rs", "Session::drop"),
    ("RawRefusal", "R/vm/mod.rs", "Session::discard_nested_input"),
    ("RawRefusal", "R/session/session_eval.rs",
        "Session::finalize_top_level_control_flow Session::refuse_nested_top_level_input
         Session::finalize_top_level_eval_value Session::eval_text Session::eval_input_with_terminated_handling
         Session::inspect_rewrite_rules Session::resume_inspect_rewrite_rules_with_input"),
    ("Publish", "R/session/session_state.rs", "EvalError"),
    ("Publish", "R/model/request_cancellation.rs", "*"),
    ("Publish", "R/model/requests.rs",
        "SessionRequestError suspended_request_error! SessionRequestFailure ReportOwner
         ReportOwner::ticketed ReportOwner::plain ReportOwner::as_generation
         ReportedOutput::at ReportedOutput::publish PendingReport PendingRequest
         PendingRequest::report PendingRequest::report_mut PendingRequest::into_report"),
    ("Publish", "R/session/request_errors.rs", "*"),
    ("Publish", "R/suspension/output.rs", "*"),
    ("Publish", "R/session/session_helpers.rs",
        "Session::messages_through Session::begin_top_level_interrupt_budget
         Session::install_accepted_request Session::activate_pending_accepted_request
         Session::pending_accepted_request_is_cancelled Session::finish_cancelled_pending_reservation
         Session::accepted_request_owned_by Session::finish_report_owner_ticket Session::cancels_owned_request
         Session::active_accepted_request_may_be_cancelled
         Session::active_accepted_request_is_cancelled Session::take_active_accepted_request
         Session::finish_active_accepted_request"),
    ("Publish", "R/session/session_requests.rs", "*"),
    ("Publish", "R/session/session_api.rs",
        "Session::accept_cancellable_request Session::reserve_request_identity
         Session::accept_after_request_exhaustion Session::cancellation_observer
         Session::request_cancel_handle
         Session::pending_input_request Session::take_pending_input_request Session::queue_input_response"),
    ("Batch", "R/session/session_eval.rs",
        "Session::take_batch_output Session::eval_script Session::eval_script_retaining_output
         Session::eval_script_with_terminated_handling Session::eval_file Session::eval_file_retaining_output"),
    ("Batch", "R/session/batch_file.rs", "*"),
    ("Batch", "R/session/session_helpers.rs",
        "Session::capture_loader_snapshot Session::restore_loader_snapshot"),
    ("Restore", "R/session/session_api.rs",
        "SnapshotRestoreMode SnapshotRestoreMode<'_>::drop Session::eval_snapshot_restore_request
         Session::restore_snapshot_request"),
];
