//! Change the actual policy source at one unique site per check. The
//! group and the expected denial are supplied separately from its pins.
use super::super::{items, source::read};
use super::{Unit, groups, signature};
use std::collections::BTreeMap;

mod extract;

fn reject(policy: &str, file: &str, changes: &[(&str, &str, &str)]) {
    // The two request controls now target separate publication policy files.
    if file == "R/session/session_requests.rs" {
        assert_eq!(changes.len(), 2);
        let (owner, stop) = changes.split_at(1);
        reject(policy, "R/session/session_requests/resume.rs", owner);
        reject(policy, "R/session/session_requests/checkpoint.rs", stop);
        return;
    }
    let (_, _, names) = groups()
        .find(|&(p, f, _)| p == policy && f == file)
        .unwrap();
    let key = format!("{policy}\t{file}");
    let expected = include_str!("policies.tsv")
        .lines()
        .find(|row| row.rsplit_once('\t').is_some_and(|(k, _)| k == key))
        .unwrap();
    let check = |source: &str| {
        let pin = signature(&Unit::parse(source), names)?;
        items::compare(&BTreeMap::from([(key.clone(), pin)]), expected)
    };
    let legal = read(file);
    check(&legal).unwrap();
    for &(name, old, new) in changes {
        assert_eq!(legal.matches(old).count(), 1, "site {name}");
        let reason = check(&legal.replace(old, new)).expect_err(name);
        assert_eq!(
            reason,
            format!("syntax, scope or target changed {key}"),
            "{name}"
        );
        println!("E2 rejected {name} -> {reason}");
    }
    check(&legal).unwrap();
}

#[test]
fn installation_and_preparation_are_not_interchangeable() {
    reject(
        "Install",
        "S/lib.rs",
        &[
            (
                "omitted first domain",
                "session.install_option_reentry_domain(option_domain::DECLARATION);",
                "",
            ),
            (
                "skip runtime preparation",
                "if session.prepare_standard_core()",
                "if true",
            ),
            (
                "rewrite the fresh kernel",
                "session.bind_core_vm_builtins(install_specs);",
                "session.bind_core_vm_builtins(|session| {
                    for spec in core_builtin_specs() { session.register_builtin(*spec); }
                    install_specs(session);
                });",
            ),
            (
                "missing companion",
                r#"spec.name == "CompoundExpression""#,
                "false",
            ),
            (
                "lost VM driver",
                "session.install_vm_feedback_driver(functional_ops::feedback::advance);",
                "",
            ),
            (
                "feature detour",
                r#"#[cfg(feature = "hash")]"#,
                r#"#[cfg(not(feature = "hash"))]"#,
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/routes.rs",
        &[
            ("grant inherited", "slot.grant != Grant::Inherited", "true"),
            (
                "stale binding",
                "slot.generation > since",
                "slot.generation >= since",
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/routes/registrations.rs",
        &[
            (
                "promoted installer fallback",
                "bindings.slots[slot].grant = grant;",
                "bindings.slots[slot].grant = Grant::Extension;",
            ),
            (
                "skipped installer values",
                "values.apply::<VERSION>(stage)",
                "Ok(())",
            ),
        ],
    );
    reject(
        "Grant",
        "R/vm/routes/registrations/system_values.rs",
        &[
            (
                "wrong trusted default",
                "TrustedSystemDownValueLhs::default_for_plus()",
                "TrustedSystemDownValueLhs::default_for_times()",
            ),
            (
                "skipped default charge",
                "stage.refresh_memory_owner(MemoryOwner::InstalledSystemDownValues);",
                "",
            ),
        ],
    );
    reject(
        "Grant",
        "B/lib.rs",
        &[("lost grant replay", "registrations.apply(stage)", "Ok(())")],
    );
    reject(
        "Grant",
        "R/session/binary_snapshot/mod.rs",
        &[
            ("other writer", "encode::<1>(self)", "encode::<2>(self)"),
            (
                "other reader",
                "import::<1>(bytes, self)",
                "import::<2>(bytes, self)",
            ),
            (
                "occupied stage",
                "capture::require_fresh(&stage, &deadline)?;",
                "",
            ),
            ("unchecked save", "read(&bytes, None, &budget)?;", ""),
            ("unchecked live rule", "order.validate(row, budget)?;", ""),
        ],
    );
    reject(
        "Grant",
        "R/session/binary_snapshot/capture.rs",
        &[(
            "untrusted down value",
            "!installed_down(stage, owner, definition)",
            "false",
        )],
    );
    reject(
        "Install",
        "R/session/binary_snapshot/install.rs",
        &[(
            "lost checked store",
            "stage.store_frozen_definition(row);",
            "",
        )],
    );
    reject(
        "Install",
        "R/session/binary_snapshot/materialize.rs",
        &[(
            "free string storage",
            "let bytes = owned.capacity();",
            "let bytes = 0;",
        )],
    );
    reject(
        "Install",
        "R/scoping/identity.rs",
        &[(
            "split counter",
            "FreshClass::Alpha.counter(),",
            "FreshClass::Local.counter(),",
        )],
    );
    reject(
        "Install",
        "R/session/binary_snapshot/validate.rs",
        &[(
            "reversed precedence",
            "previous < score",
            "previous > score",
        )],
    );
    reject(
        "Schedule",
        "R/vm/feedback.rs",
        &[
            (
                "advance without waiting",
                "self.awaiting_answer = matches!(step, Step::Evaluate(_));",
                "self.awaiting_answer = false;",
            ),
            (
                "wrong arity",
                "Some(usize::from(self.awaiting_answer))",
                "Some(0)",
            ),
        ],
    );
    reject(
        "Schedule",
        "S/functional_ops/feedback/mod.rs",
        &[(
            "wrong cursor",
            "iteration::start(s, name, args)?",
            "folds::start(s, name, args, None)?",
        )],
    );
    reject(
        "Sequence",
        "R/accounting_mode/continuation.rs",
        &[(
            "inactive alias",
            "use super::*;",
            "#[cfg(any())] use super::AccountingContext as Forward; use super::*;",
        )],
    );
    reject(
        "Enqueue",
        "R/suspension/core.rs",
        &[(
            "changed macro expansion",
            "{{ $session.insert_suspension_frame($frame) }}",
            "{{ drop($frame) }}",
        )],
    );
}

#[test]
fn a_matching_wait_kind_does_not_grant_a_slot() {
    reject(
        "ValidateNative",
        "R/vm/machine/native.rs",
        &[
            ("old generation", "Some(*at) != owner", "true"),
            (
                "wrong prompt",
                "s.pending_input_request() == Some(request)",
                "true",
            ),
            (
                "borrowed wrong child",
                "old == new && n < m",
                "old != new || n == m",
            ),
            (
                "unconsumed operand",
                "len.checked_sub(self.base) != Some(1)",
                "len < self.base",
            ),
            (
                "pause as input",
                "Err(EvalError::InputRequired { .. } | EvalError::VmPaused) =>",
                "Err(EvalError::VmPaused) => Ok(()), Err(EvalError::InputRequired { .. }) =>",
            ),
        ],
    );
    reject(
        "Transfer",
        "R/vm/machine/handoff.rs",
        &[(
            "reserve foreign generation",
            "slot.child == self.vm_input_slot()",
            "slot.child != self.vm_input_slot()",
        )],
    );
    reject(
        "Park",
        "R/vm/boundary.rs",
        &[
            (
                "wrong wake base",
                "if machine.values.len() != *base",
                "if machine.values.len() < *base",
            ),
            (
                "double push",
                "machine.values.push(value);",
                "machine.values.push(value.clone()); machine.values.push(value);",
            ),
            (
                "debugger operand",
                "if input.is_some() {",
                "if input.is_none() {",
            ),
        ],
    );
    reject(
        "Wake",
        "R/suspension/core/vm_wake.rs",
        &[
            (
                "wrong channel",
                "(None, None) => None,",
                "(_, None) => None,",
            ),
            (
                "leak on normal or error wake",
                "self.consume_wake_origin_cursor_entries(wake_generation);\n                value",
                "value",
            ),
            (
                "panic in production bookkeeping",
                "Err(payload) => {\n                self.consume_wake_origin_cursor_entries(wake_generation);",
                "Err(payload) => {\n                assert!(self.retained_cursor_discipline().is_ok());\n                self.consume_wake_origin_cursor_entries(wake_generation);",
            ),
        ],
    );
    reject(
        "Wake",
        "R/suspension/core/vm_resume.rs",
        &[
            ("late receiver", "install(&mut owner.frames, context);", ""),
            (
                "wrong queue end",
                "frames.push_front_typed(context, next);",
                "frames.push_back_typed(context, next);",
            ),
            (
                "wrong enclosing decode",
                "decode_completion::<O>(outcome)",
                "decode_completion::<Expr>(outcome)",
            ),
        ],
    );
    reject(
        "Codec",
        "R/suspension/typed/adapter.rs",
        &[(
            "generic target swap",
            "decode::<F::Input>(slot, CodecKey::new())",
            "decode::<F::Output>(slot, CodecKey::new())",
        )],
    );
}

#[test]
fn publication_and_retirement_are_owner_specific() {
    reject(
        "Park",
        "R/suspension/core.rs",
        &[
            ("lose caller suffix", "nested.append(&mut suffix);", ""),
            (
                "reuse generation",
                "let generation = SuspensionGeneration(self.next_generation);",
                "let generation = SuspensionGeneration(0);",
            ),
        ],
    );
    reject(
        "Publish",
        "R/session/session_requests.rs",
        &[
            (
                "retire other request",
                "let owner = pending.owner;",
                "let owner = ReportOwner::plain();",
            ),
            (
                "mask debugger stop",
                "session if session.vm_paused()",
                "session if false",
            ),
        ],
    );
    reject(
        "RawRefusal",
        "R/session/session_eval.rs",
        &[("leave nested wait", "self.discard_nested_input();", "")],
    );
    reject(
        "Restore",
        "R/session/session_api.rs",
        &[(
            "retain failed restore",
            "self.abandon_pending_suspension(AbandonReason::FailedSnapshotRestore);",
            "",
        )],
    );
    reject(
        "Abandon",
        "R/suspension/core/abandon.rs",
        &[
            (
                "skip rollback",
                "self.rollback_capture_output(frame.output_boundary());",
                "",
            ),
            (
                "skip nested retirement",
                "self.abandonment_worklist.push(nested);",
                "",
            ),
        ],
    );
}

#[test]
fn program_counter_and_request_epochs_are_bound() {
    reject(
        "Schedule",
        "R/vm/machine/instructions.rs",
        &[("skip pending instruction", "self.pc += 1;", "self.pc += 2;")],
    );
    reject(
        "Interrupt",
        "R/vm/pause.rs",
        &[(
            "reuse pause epoch",
            "debug.trigger.state.store(closed, Ordering::Release);",
            "debug.trigger.state.store(current, Ordering::Release);",
        )],
    );
    reject(
        "Publish",
        "R/model/request_cancellation.rs",
        &[(
            "foreign cancellation handle",
            "Arc::ptr_eq(&self.control, control)",
            "true",
        )],
    );
    reject(
        "Publish",
        "R/model/requests.rs",
        &[(
            "detach report generation",
            "Self(Some(generation))",
            "Self(None)",
        )],
    );
}

#[test]
fn shared_receivers_require_their_actual_request_and_slot() {
    reject(
        "Publish",
        "R/session/session_api.rs",
        &[("reuse identity", "generation.get() + 1", "generation.get()")],
    );
    reject(
        "Input",
        "R/builtins_input.rs",
        &[(
            "wrong input kind",
            "RuntimeInputRequest::new(prompt).input(),",
            "RuntimeInputRequest::new(prompt).input_string(),",
        )],
    );
    reject(
        "Profile",
        "R/vm/profile/live.rs",
        &[(
            "sample input wait",
            "let sample = !input && self.clock.is_some();",
            "let sample = input && self.clock.is_some();",
        )],
    );
    reject(
        "Arm",
        "R/vm/scope/observe.rs",
        &[("skip arm", "s.note_accounting_arm();", "")],
    );
    reject(
        "Fallback",
        "R/definitions/application/down_values/default_fallback.rs",
        &[(
            "false fallback output",
            "type Output = Option<Expr>;",
            "type Output = Expr;",
        )],
    );
    reject(
        "Codec",
        "R/suspension/typed/resume_token.rs",
        &[(
            "skip repeated receiver",
            "session.insert_typed_suspension_frame(fresh);",
            "",
        )],
    );
}

#[test]
fn selector_completion_is_scoped_to_the_producing_turn() {
    reject(
        "Schedule",
        "R/vm/machine/run.rs",
        &[(
            "disabled settled turns",
            "!TRACKED && state.settled.is_some() && !self.release_spent()",
            "false",
        )],
    );
    reject(
        "Segment",
        "R/vm/machine/settled/producer.rs",
        &[(
            "leaked invocation",
            "self.session.engine.debug.selection = self.outer;",
            "self.session.engine.debug.selection = None;",
        )],
    );
    reject(
        "Segment",
        "R/vm/machine/settled/dependencies/inputs.rs",
        &[(
            "ignored earlier operand",
            "prepared = false;",
            "prepared = true;",
        )],
    );
    reject(
        "Selection",
        "R/vm/reconstruct/library.rs",
        &[(
            "cursor discarded a failed return",
            "settled::record(state, s, depth, self.base, value);",
            "settled::discard(state, self.base);",
        )],
    );
}

#[test]
fn hosted_reentry_and_selector_ancestry() {
    reject(
        "Interrupt",
        "R/vm/pause.rs",
        &[("ignored debugger stop", "debug.take_stop(latched)", "false")],
    );
    reject(
        "Schedule",
        "R/vm/machine/run.rs",
        &[(
            "skipped unstable body",
            "own_value.is_none() && !stable",
            "false",
        )],
    );
    reject(
        "Schedule",
        "R/vm/bytecode.rs",
        &[(
            "lost reusable module slot",
            "template.active = false;",
            "template.active = true;",
        )],
    );
    reject(
        "Schedule",
        "R/vm/bytecode/feedback.rs",
        &[(
            "excluded live selector",
            "self.program.may_select = true;",
            "self.program.may_select = false;",
        )],
    );
    reject(
        "Schedule",
        "R/vm/frames.rs",
        &[(
            "ignored traced selector",
            "Self::Selecting | Self::TracedSelecting(_) => Some(true)",
            "Self::Selecting | Self::TracedSelecting(_) => None",
        )],
    );
    reject(
        "Schedule",
        "R/vm/trace.rs",
        &[(
            "trace overwrote selector prefix",
            "CallerPrefix::new(Some(depth), code.callers.selector())",
            "CallerPrefix::new(Some(depth), None)",
        )],
    );
    reject(
        "Segment",
        "R/vm/machine/settled/dependencies/guards.rs",
        &[(
            "cached the oldest caller",
            "youngest.get_or_insert(index);",
            "youngest = Some(index);",
        )],
    );
    reject(
        "Selection",
        "R/vm/machine/guarded_scalar.rs",
        &[(
            "dropped scalar return handler",
            "catch_return: true,",
            "catch_return: false,",
        )],
    );
    reject(
        "Selection",
        "R/kernel_data/control_data/branching_loops/iteration/vm.rs",
        &[(
            "rebound a dirty iterator",
            "s.dynamic_scope_symbol_state_is_clean(symbol)",
            "true",
        )],
    );
}

#[test]
fn ordered_publication_and_retirement_are_one_request() {
    reject(
        "Publish",
        "R/session/session_requests/ordered.rs",
        &[(
            "promote the wrong output mode",
            "pending.order().is_some() != ordered",
            "pending.order().is_some() == ordered",
        )],
    );
    reject(
        "Publish",
        "R/session/session_requests/publication.rs",
        &[
            (
                "skip withheld messages",
                "message_cut.min(print_cut)",
                "message_cut.max(print_cut)",
            ),
            (
                "group prints before messages",
                "if print.at < message.at",
                "if true",
            ),
        ],
    );
    reject(
        "Publish",
        "R/session/session_requests/retirement.rs",
        &[
            (
                "invent a cancellation notice",
                "let appended = self.messages.len() > before;",
                "let appended = true;",
            ),
            (
                "retain unreturned response across cleanup",
                "drop(result);",
                "",
            ),
        ],
    );
    reject(
        "Publish",
        "R/model/output_log.rs",
        &[(
            "lose survivor stamp",
            "self.items.swap(write, read);",
            "self.items[write].0 = self.items[read].0;",
        )],
    );
    reject(
        "Publish",
        "R/print_sink/ordered.rs",
        &[(
            "forget blocked payload",
            "writer.payload += line.capacity();",
            "writer.payload += 0;",
        )],
    );
    reject(
        "Retire",
        "R/debug_tools/monitor/vm.rs",
        &[(
            "ignore ordered writer error",
            "s.emit_monitor_display(index, &value)?;",
            "let _ = s.emit_monitor_display(index, &value);",
        )],
    );
}

#[test]
fn retained_cursor_admission_is_entry_scoped() {
    // The sealed driver surface verifies the turn before any effect, and the
    // store's arm flip pairs the lease with the charged flag: removing
    // either discipline must change the pinned Retain digest.
    reject(
        "Retain",
        "R/accounting_mode/cursor/ops.rs",
        &[
            (
                "unverified turn",
                concat!(
                    "        if self.retained_cursor_bytes(turn).is_none() {\n",
                    "            return Err(cursor_drift());\n",
                    "        }\n",
                    "        let pushed = retained_expr_bytes(&answer);",
                ),
                "        let pushed = retained_expr_bytes(&answer);",
            ),
            (
                "skip shared transfer release",
                "self.consume_retained_cursor_entry(turn);",
                "",
            ),
            (
                "skip child retirement on refusal",
                "self.discard_nested_input();",
                "",
            ),
            (
                "freeze without shell admission",
                "self.enforce_active_memory_limit_for_projected_bytes(typed_allocation_bytes::<F>())?;",
                "",
            ),
            (
                "omit stale front reconcile",
                "self.refresh_memory_owner(MemoryOwner::ResumingSuspension);",
                "",
            ),
            (
                "recharge original instead of clone",
                "let cloned = retained_expr_bytes(&current);",
                "let cloned = pushed;",
            ),
        ],
    );
    reject(
        "Retain",
        "R/accounting_mode/cursor/mod.rs",
        &[
            ("flip without lease", "if !entry.charged {", "if false {"),
            (
                "skip entry or wake admission",
                "self.enforce_active_memory_limit_for_projected_bytes(bytes.saturating_add(extra))?;",
                "",
            ),
            (
                "admit the payload without the cold slot and ledger",
                "bytes.saturating_add(extra)",
                "bytes",
            ),
            (
                "grow beyond the admitted slot count",
                "slots.reserve_exact(additional);",
                "",
            ),
        ],
    );
}
