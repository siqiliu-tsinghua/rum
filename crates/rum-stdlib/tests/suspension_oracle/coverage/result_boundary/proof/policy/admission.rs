//! A named cut has no authority to reclassify a native Rust result. On
//! the way in, installation and live grants choose between native_call,
//! the VM's own PC/cursor, or refusal. On the way out the native owner
//! validates the borrowed child before accepting a forwarded input.
use super::Group;

pub(super) const GROUPS: &[Group] = &[
    ("Install", "S/lib.rs", "install_specs install_core"),
    ("Install", "R/builtin_catalog.rs",
        "core_builtin_specs default_builtin_dispatch_spec default_builtin_dispatch_spec_for_symbol"),
    ("Install", "R/metadata.rs",
        "BuiltinDispatch BuiltinFn BuiltinSpec BuiltinSpec::new BuiltinSpec::ordinary
         BuiltinSpec::ordinary_with_hold BuiltinSpec::ordinary_with_attributes
         BuiltinSpec::with_fallback_dispatch Attribute::parse_name"),
    ("Install", "R/session/session_state.rs",
        "Session::empty Session::default StockCore Session::install_stock_core
         Session::prepare_standard_core Session::fresh_standard_state
         SuspendedBuiltinSpec SuspendedBuiltinSpec::from"),
    ("Install", "R/session/session_api.rs",
        "Session::new Session::with_config Session::register_builtin Session::registered_builtin_specs
         Session::install_system_own_value Session::install_system_down_value
         TrustedSystemDownValueLhs::default_for_plus TrustedSystemDownValueLhs::default_for_times
         TrustedSystemDownValueLhs::arithmetic_default TrustedSystemDownValueLhs::new"),
    ("Install", "R/vm/mod.rs",
        "BUILTINS Engine Session::registering_builtin Session::bind_core_vm_builtins
         Session::install_vm_feedback_driver Session::vm_witness_admitted error"),
    ("Grant", "R/vm/routes.rs", "*"),
    ("Grant", "R/vm/routes/registrations.rs", "*"),
    ("Grant", "R/vm/routes/registrations/system_values.rs", "*"),
    ("Grant", "R/vm/bytecode/guards.rs", "*"),
    ("Grant", "R/vm/bytecode/reads.rs", "*"),
    ("Grant", "R/resolution.rs",
        "Session::builtin_dispatch_spec_for_symbol Session::cached_builtin_dispatch_spec_for_symbol
         Session::bump_attribute_revision Session::invalidate_attribute_sets Session::invalidate_stage_epoch"),
    ("Grant", "R/vm/dispatch.rs",
        "Session::vm_build_target Session::vm_build_spec admitted admitted_symbol
         canonical_eager_handler admit_route attributes_match Session::extension_spec
         Session::vm_metadata_head Session::vm_unregistered_head
         Machine::extension Session::invoke_vm_handler Session::invoke_vm_body
         Session::invoke_build_body Session::run_build_handler dispatch"),
    // Explicit and inherited grants cannot use any of these direct native
    // sites as an alternative to Machine::extension.
    ("Dispatch", "R/vm/guest/build.rs",
        "Code::resolve_build Code::redirect_build Machine::build Machine::complete_build
         Built BuildProof Session::finish_build Session::finish_release Session::finish_part Session::invoke_build"),
    ("Dispatch", "R/vm/guest/arithmetic.rs", "Machine::eager_primitive Machine::literal_numeric_call"),
    ("Dispatch", "R/vm/scope/control.rs", "start resume"),
    // The ordinary ReleaseHold handler and the VM tail share a guest-free
    // walk. Include its scratch owner and the native suspension boundary.
    ("Dispatch", "R/builtin_adapters.rs", "builtin_release_hold"),
    ("Dispatch", "R/hold_thread.rs",
        "Session::release_arity_error Session::eval_release_hold
         EvalReleaseHoldSuspensionFrame EvalReleaseHoldSuspensionFrame::resume"),
    ("Dispatch", "R/hold_thread/release.rs", "*"),
    ("Dispatch", "R/kernel_data/rebuild_budget.rs", "*"),
    ("Dispatch", "R/vm/reconstruct/library/options.rs", "validated start Session::vm_option_step"),
    ("Dispatch", "R/vm/profile/ranges.rs",
        "Session::profile_leaf Session::profile_build_leaf Session::profile_admitted_leaf"),
    ("Dispatch", "R/eval_dispatch/mod.rs",
        "Session::run_builtin_handler Session::run_call_dispatch_stage Session::try_dispatch_builtin_call
         Session::finish_builtin_dispatch CallBuiltinSpec BuiltinSpec::handler SuspendedBuiltinSpec::handler
         RunCallDispatchStageSuspensionFrame RunCallDispatchStageSuspensionFrame::unchecked_builtin
         RunCallDispatchStageSuspensionFrame::builtin RunCallDispatchStageSuspensionFrame::resume"),
    // The legacy ordinary pointer remains distinct from the companion.
    ("Ordinary", "S/control_flow.rs", "dispatch eval_compound_expression"),
    ("Ordinary", "R/kernel_data/control_data/mod.rs", "Session::eval_control_data_builtin"),
    ("Ordinary", "R/kernel_data/control_data/branching_loops.rs",
        "Session::eval_compound_expression Session::resume_compound_expression_from_index
         Session::resume_compound_expression_after_item"),
    ("Ordinary", "R/kernel_data/control_data/branching_loops/resume_frames.rs",
        "ResumeCompoundExpressionFromIndexSuspensionFrame
         ResumeCompoundExpressionFromIndexSuspensionFrame::resume"),
    ("Arm", "R/accounting_mode/mod.rs", "*"),
    ("Arm", "R/vm/machine/meter.rs", "*"),
    ("Arm", "R/vm/scope/observe.rs", "*"),
    ("Schedule", "R/vm/scope/mod.rs",
        "SUPPORT Next Scope Phase Retirement Retirement::output_boundary Retirement::restore
         Phase::retirement Phase::resume Phase::resume_inner Machine::scope_step Machine::raise
         Scope::armed_cleanup Scope::pending_literal Scope::has_pending_literal
         Scope::parked_literal_delivery"),
    ("Retire", "R/debug_tools/monitor/vm.rs",
        "Monitor Monitor::retires_input Monitor::retirement Monitor::resume render"),
    ("Retire", "R/debug_tools/monitor.rs", "*"),
    ("Sequence", "R/accounting_mode/continuation.rs", "*"),
    ("Saved", "S/functional_ops/feedback/prepared.rs", "*"),
    // The retained-cursor store and its sealed driver surface are the
    // policy-covered bodies of the retained-cursor admission ports: any
    // change to either module fails the pinned digest.
    ("Retain", "R/accounting_mode/cursor/mod.rs", "*"),
    ("Retain", "R/accounting_mode/cursor/ops.rs", "*"),
    ("Schedule", "S/functional_ops/feedback/mod.rs", "Transition Start advance"),
    ("Schedule", "R/vm/feedback.rs", "FAMILY Driver Step Cursor Fold Phase Feedback Feedback::advance"),
    ("Schedule", "R/vm/trace.rs", "super::machine::Machine::trace_depth"),
    ("Schedule", "R/vm/frames.rs", "Frame Code CallerPrefix CallerPrefix::new CallerPrefix::depth CallerPrefix::selector Callback Each Each::prepared_fold Each::advance Each::positions Code::new Code::check_compact_pass Each::new"),
    ("Schedule", "R/vm/bytecode.rs", "Program Program::compile Program::release_block Compiler<'_,'_>::child Compiler<'_,'_>::emit Compiler<'_,'_>::emit_inner"),
    ("Schedule", "R/vm/bytecode/feedback.rs", "Compiler<'_,'_>::extended Compiler<'_,'_>::input_arguments"),
    ("Schedule", "R/vm/bytecode/branches.rs", "Compiler<'_,'_>::compound_items Program::prepared_control"),
    ("Schedule", "R/vm/guest/mod.rs",
        "Machine::push_expression Machine::push_expression_compiled Machine::parse_reply
         Machine::dispatch_prepared Machine::push_call_stage Machine::finish_call
         Code::literal_fold Code::feedback Code::prepare_arguments
         admit_system_name dispatch_arguments"),
    ("Schedule", "R/vm/machine/instructions.rs", "Code::issue Code::issue_cold operand_fault Code::each"),
    ("Schedule", "R/vm/machine/run.rs", "Machine::run Machine::poll_turn Machine::turns"),
    // The two selection routes share the public callback signatures.
    // Pin the invocation scope, producer decisions and cursor return paths.
    ("Selection", "R/vm/reconstruct/library.rs", "*"),
    ("Selection", "R/vm/lazy.rs", "*"),
    ("Selection", "S/lazy/vm.rs", "*"),
    ("Selection", "S/structure_ops/surface.rs",
        "eval_first first_ready resolve_first_like invalid_empty_structural_selection_call"),
    ("Selection", "S/structure_ops/surface/lazy_completion.rs", "complete"),
    ("Selection", "R/kernel_data/structure_data/selectors.rs", "Session::eval_part"),
    ("Selection", "R/kernel_data/structure_data/mod.rs", "part_projection"),
    ("Selection", "R/vm/prepared/mod.rs", "Prepared::forward"),
    ("Selection", "R/vm/prepared/literal.rs",
        "Machine::prepared_call Machine::finish_prepared_call"),
    ("Selection", "R/vm/machine/instructions.rs", "Machine::push_unstable_symbol"),
    ("Selection", "R/vm/machine/guarded_scalar.rs", "Machine::push_guarded_scalar Machine::guarded_scalar_turn"),
    ("Selection", "R/vm/reconstruct/mod.rs", "Reconstruction::advance_turn"),
    ("Selection", "R/vm/reconstruct/definitions.rs",
        "Reconstruction::selected_binding Reconstruction::compact_pattern Reconstruction::scan
         Reconstruction::matched_definition Reconstruction::apply_matched_definition
         Reconstruction::observe_condition"),
    ("Selection", "R/vm/reconstruct/choices.rs", "Lengths"),
    ("Selection", "R/vm/reconstruct/partitions.rs", "Partitions::selection"),
    ("Selection", "R/vm/reconstruct/match_positions.rs", "*"),
    ("Selection", "R/vm/reconstruct/collect.rs", "Reconstruction::walk_collect"),
    ("Selection", "R/tree_walkers/post_order.rs", "PostOrderPathTraversal::argument_path"),
    ("Selection", "R/definitions/application/fast_match.rs",
        "Session::try_fast_definition_match_compiled Session::definition_lhs_could_match_candidate
         Session::vm_nested_definition_match"),
    ("Selection", "R/vm/reconstruct/rewrite.rs",
        "Task Reconstruction::rewrite_step Reconstruction::children Rewrite::build"),
    ("Selection", "R/vm/reconstruct/rewrite/origins.rs", "*"),
    ("Selection", "R/vm/scope/bindings.rs", "Bindings::initializer Bindings::substitutions"),
    ("Selection", "R/vm/control.rs", "Logic::residual_shape"),
    ("Selection", "R/debug_tools/test_report/vm.rs", "ReportPhase::input_index"),
    ("Selection", "R/kernel_data/control_data/branching_loops/iteration/vm.rs",
        "Iteration::collected_position Iteration::rearm_known_named"),
    ("Profile", "R/vm/profile/plan.rs", "Active::instruction"),
    // A shared E1 receiver. A direct miss can enter the ordinary scan,
    // so neither the miss nor the optional output is a value tail.
    ("Fallback", "R/definitions/application/down_values.rs",
        "Session::try_apply_down_values Session::try_apply_down_values_fallback"),
    ("Fallback", "R/definitions/application/down_values/default_fallback.rs", "*"),
    ("Fallback", "R/definitions/application/default_values.rs", "*"),
    ("ValidateNative", "R/vm/machine/native.rs", "*"),
    ("Input", "R/model/messages.rs",
        "RuntimeInputKind RuntimeInputRequest RuntimeInputRequest::new RuntimeInputRequest::input
         RuntimeInputRequest::input_string RuntimeInputRequest::password"),
    ("Input", "R/builtin_adapters.rs", "builtin_input builtin_input_string"),
    ("Input", "R/builtins_input.rs",
        "InputOptionsError Session::compile_input_request Session::parse_input_options
         Session::invalid_input_options_call split_input_prompt_and_options
         is_input_option_start_expr collect_input_option_expr input_option_name render_print_fragment
         Session::eval_input_string Session::vm_input_text Session::eval_input
         Session::drive_input_request Session::resume_input_after_text
         EvalInputSuspensionFrame EvalInputSuspensionFrame::resume
         ResumeInputAfterTextSuspensionFrame ResumeInputAfterTextSuspensionFrame::resume"),
];
