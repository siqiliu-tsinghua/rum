//! Keep argument values on the machine stack until the single Build. Only
//! a live, attested ordinary owner can consume them after definition lookup.
use super::*;

#[cfg(test)]
mod tests;
use crate::runtime::vm::bytecode::{Block, Instruction};
use crate::runtime::vm::machine::settled::release;
use crate::runtime::vm::{reconstruct::library::LibraryCall, routes::Owner};

/// Witness a fresh ordinary Build after resolution, admission and policy.
/// Consumed synchronously. No continuation or other native entry holds one.
pub(in crate::runtime) struct BuildProof(());

pub(in crate::runtime::vm) enum Built {
    Return(Expr),
    Failed(Expr),
    Evaluate(Expr),
    Release(SharedArgs),
    Library(Symbol, SharedArgs),
}
use crate::runtime::{
    AttributeSet, CallArgumentMode, CallArgumentPlan, ThreadingDispatch, append_prepared_argument,
    append_prepared_list_argument, plan_call_argument_preparation, prepared_argument_splices,
    prepared_list_argument_drops_nothing, unevaluated_wrapper_arg,
};

// The shared syntax helpers recognize System spellings. A host can also
// supply a different symbol with the same text. That call remains data: it
// is neither an Evaluate/Unevaluated escape nor a splicing Sequence.
fn generated_call(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { head, .. } if expr_as_symbol(head).and_then(Symbol::identity).is_some())
}

pub(in crate::runtime::vm) fn plan_argument(
    attrs: AttributeSet,
    index: usize,
    expr: Expr,
) -> CallArgumentPlan {
    if !generated_call(&expr) {
        return plan_call_argument_preparation(attrs, index, expr);
    }
    CallArgumentPlan {
        expr,
        mode: if attrs.hold_attribute().holds_argument(index) {
            CallArgumentMode::Hold
        } else {
            CallArgumentMode::Evaluate
        },
        allow_sequence_splice: !attrs.blocks_evaluate_override(),
    }
}

#[inline]
pub(in crate::runtime::vm) fn append_argument(
    prepared: &mut Vec<Expr>,
    value: Expr,
    splice: bool,
    hold: bool,
    list: bool,
) {
    let splice = splice && !generated_call(&value);
    if list {
        append_prepared_list_argument(prepared, value, splice, hold);
    } else {
        append_prepared_argument(prepared, value, splice, hold);
    }
}

impl Code {
    /// The preceding symbol read may itself have parked. If the head changed,
    /// or an earlier expression changed the hold plan, none of this range's
    /// operands has run yet. Transfer the original syntax, never the results
    /// of preparing it under the wrong head. Lexical substitution can expose
    /// a new direct wrapper too.
    pub(in crate::runtime::vm) fn resolve_build(
        &mut self,
        s: &Session,
        block: &Block,
        end: usize,
        head: Expr,
    ) -> Result<Option<Expr>, EvalError> {
        let Some(Instruction::Guest(Op::Build(name, attrs, _))) = block.get(end) else {
            return Err(error("missing structural VM build"));
        };
        if expr_as_symbol(&head) == Some(name)
            && s.attribute_set_for_symbol(name) == *attrs
            && (self.locals.is_empty()
                || (block.template_tag.is_some()
                    && self
                        .locals
                        .iter()
                        .all(|local| matches!(local, Expr::Atom(Atom::Symbol(_))))))
        {
            return Ok(None);
        }
        let Some(Instruction::Guest(Op::FinishCall(source))) = block.get(end + 1) else {
            return Err(error("missing structural VM source"));
        };
        self.redirect_build(source, end + 1, head).map(Some)
    }

    pub(in crate::runtime::vm) fn redirect_build(
        &mut self,
        source: &Held,
        end: usize,
        head: Expr,
    ) -> Result<Expr, EvalError> {
        let Expr::Call { args, .. } = source.instantiate(&self.locals) else {
            return Err(error("invalid structural VM source"));
        };
        self.pc = end;
        Ok(Expr::call_with_shared_args(head, args))
    }
}

impl Session {
    pub(in crate::runtime::vm) fn build_arguments(
        &self,
        name: Symbol,
        attrs: AttributeSet,
        operands: Vec<Expr>,
        slots: &[(CallArgumentMode, bool)],
    ) -> Result<(SharedArgs, Option<SharedArgs>), EvalError> {
        #[cfg(test)]
        held_atom::note(name, false);
        let metadata = self.vm_build_spec(name)?.is_none();
        self.pack_arguments(
            &Expr::Atom(Atom::Symbol(name)),
            attrs,
            operands,
            slots.iter().copied(),
            metadata,
        )
    }

    fn build_needs_scan(&self, name: Symbol, attrs: AttributeSet, args: &[Expr]) -> bool {
        let scan_upvalues = self.has_up_value_definitions
            && !attrs.contains(Attribute::HoldAllComplete)
            && args.iter().any(|arg| {
                crate::runtime::upvalue_tag_symbol_at_position(arg)
                    .and_then(|symbol| self.definitions.get(symbol))
                    .is_some_and(|d| !d.up_values.is_empty())
            });
        let scan_downvalues = self
            .definitions
            .get(&name)
            .is_some_and(|d| !d.down_values.is_empty());
        scan_upvalues || scan_downvalues
    }

    /// Inline Build and the suspended application cursor use the same slot
    /// contract: an active slot holds its answer, a literal its raw syntax.
    pub(in crate::runtime::vm) fn pack_arguments(
        &self,
        head: &Expr,
        attrs: AttributeSet,
        operands: Vec<Expr>,
        slots: impl Iterator<Item = (CallArgumentMode, bool)>,
        can_miss: bool,
    ) -> Result<(SharedArgs, Option<SharedArgs>), EvalError> {
        let list = is_system_symbol_name(head, "List");
        let hold = attrs.sequence_hold();
        let mut prepared = Vec::with_capacity(operands.len());
        let mut wrappers = Vec::new();
        for (value, (mode, splice)) in operands.into_iter().zip(slots) {
            let value = if mode == CallArgumentMode::StrippedUnevaluated {
                let inner = unevaluated_wrapper_arg(&value)
                    .ok_or_else(|| error("invalid structural Unevaluated operand"))?
                    .clone();
                let splice = splice && !generated_call(&inner);
                if can_miss
                    && !prepared_argument_splices(&inner, splice, hold)
                    && !(list && prepared_list_argument_drops_nothing(&inner, splice, hold))
                {
                    wrappers.push((prepared.len(), value));
                }
                inner
            } else {
                value
            };
            append_argument(&mut prepared, value, splice, hold, list);
        }
        // Only an unconsumed call restores Unevaluated. Restore in original
        // prepared order, before Flat/Orderless can move those positions.
        let restore = if wrappers.is_empty() {
            None
        } else {
            let mut restored = prepared.clone();
            for (i, wrapper) in wrappers {
                restored[i] = wrapper;
            }
            Some(self.normalize_call_args_shared(head, restored.into(), attrs))
        };
        Ok((
            self.normalize_call_args_shared(head, prepared.into(), attrs),
            restore,
        ))
    }
}

impl Machine {
    /// After ResolveBuild and literal substitution, one raw atom under
    /// ordinary Hold cannot splice, normalize, thread or need restoration.
    /// With no scan or listable observation there is no guest work before
    /// finish_build's live vm_build_spec. This does not grant a handler.
    pub(in crate::runtime::vm) fn can_finish_held_atom(
        &self,
        s: &Session,
        name: Symbol,
        attrs: AttributeSet,
        operands: &[Expr],
    ) -> bool {
        let immediate = matches!(operands, [Expr::Atom(_)])
            && name.is_system_name("Hold")
            && name.identity().is_none()
            && attrs
                == AttributeSet::from_hold(crate::runtime::HoldAttribute::HoldAll)
                    .with(Attribute::Protected)
            && s.attribute_set_for_symbol(&name) == attrs
            && unobserved(&self.program, s)
            && !rum_core::repr_profile_enabled()
            && !s.build_needs_scan(name, attrs, operands);
        #[cfg(test)]
        if immediate {
            held_atom::note(name, true);
        }
        immediate
    }

    pub(in crate::runtime::vm) fn build(
        &mut self,
        s: &mut Session,
        name: Symbol,
        attrs: AttributeSet,
        args: SharedArgs,
        restore: Option<SharedArgs>,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        let head = Expr::Atom(Atom::Symbol(name));
        match self.listable(s, &head, &args, attrs, profile)? {
            ThreadingDispatch::Threaded(expr) => return self.push_expression(s, expr, false),
            ThreadingDispatch::Mismatch => {
                self.values.push(Expr::call_with_shared_args(head, args));
                return Ok(());
            }
            ThreadingDispatch::NotApplicable => (),
        }
        if !name.is_system() && self.scoped_options_call(s, name, &args, profile)? {
            return Ok(());
        }
        if s.build_needs_scan(name, attrs, &args) {
            return self.scan_prepared(s, head, args, Some((name, restore)));
        }
        self.complete_build(s, name, args, restore)
    }

    /// Only after ruling out threading, scoped options and definition scans.
    pub(in crate::runtime::vm) fn complete_build(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        restore: Option<SharedArgs>,
    ) -> Result<(), EvalError> {
        // Explicit observations walk even an unarmed machine. Preserve
        // an independent enclosing request without installing a meter.
        let sample = (observes_memory(name) && s.current_memory_limit.is_none()).then(|| {
            let enclosing = s.engine.active_bytes();
            s.set_vm_active_bytes(enclosing.saturating_add(self.payload_bytes()));
            enclosing
        });
        self.publish_output_caller(s, name);
        let result = s.finish_build(name, args, restore);
        if let Some(enclosing) = sample {
            s.set_vm_active_bytes(enclosing);
        }
        match result? {
            Built::Return(value) => self.values.push(value),
            Built::Failed(value) => {
                self.record_failure(s, &value);
                self.values.push(value);
            }
            Built::Evaluate(expr) => return self.push_expression(s, expr, false),
            Built::Release(args) => return release::complete(self, s, args),
            Built::Library(owner, args) => self.push_frame(Frame::Library(Box::new(
                LibraryCall::new(owner, args, self.values.len()),
            ))),
        }
        Ok(())
    }
}

impl Session {
    /// Recheck after a potentially suspending definition miss. Only installed
    /// handlers consume arguments. All guest edges issue on this machine.
    pub(in crate::runtime::vm) fn finish_build(
        &mut self,
        name: Symbol,
        args: SharedArgs,
        restore: Option<SharedArgs>,
    ) -> Result<Built, EvalError> {
        if let Some((spec, owner)) = self.vm_build_spec(name)? {
            if self.value_q_refuses_capability(spec.capability)
                && !self.capability_policy.allows(spec.capability)
            {
                return Err(EvalError::Cancelled);
            }
            if let Err(denied) = self.ensure_capability_allowed(spec.name, spec.capability) {
                return Ok(Built::Return(denied));
            }
            if owner == Owner::Library {
                return Ok(Built::Library(name, args));
            }
            if matches!(owner, Owner::Evaluate | Owner::Release) {
                if name.is_system_name("ReleaseHold") {
                    return self.finish_release(name, args);
                }
                if let [body] = args.as_ref() {
                    return Ok(Built::Evaluate(body.clone()));
                }
                // The non-unary form is residual. Never call the native
                // Evaluate handler: its unary arm enters guest evaluation.
            } else {
                if name.is_system_name("Part") {
                    return self.finish_part(&name, &args, spec.handler, spec.memory_growth);
                }
                return self.invoke_build(
                    name,
                    &args,
                    spec.handler,
                    spec.name,
                    spec.memory_growth,
                    Some(BuildProof(())),
                );
            }
        }
        Ok(Built::Return(Expr::call_with_shared_args(
            Expr::Atom(Atom::Symbol(name)),
            restore.unwrap_or(args),
        )))
    }

    // Keep the ReleaseHold-only attribute check out of ordinary Build.
    #[inline(never)]
    fn finish_release(&self, name: Symbol, args: SharedArgs) -> Result<Built, EvalError> {
        use crate::runtime::vm::{dispatch::attributes_match, routes::descriptor};
        if !self
            .builtin_dispatch_spec_for_symbol(&name)
            .is_some_and(|spec| attributes_match(self, name, descriptor(&name), spec))
        {
            return Err(error("unsupported handler or attributes for ReleaseHold"));
        }
        Ok(Built::Release(args))
    }

    #[inline(never)]
    fn finish_part(
        &mut self,
        name: &Symbol,
        args: &SharedArgs,
        handler: Option<BuiltinFn>,
        growth: crate::runtime::MemoryGrowthContract,
    ) -> Result<Built, EvalError> {
        if let Some(tail) = crate::runtime::vm::lazy::part_tail(args) {
            return Ok(Built::Evaluate(tail));
        }
        let (result, failed) =
            self.selection_result(|s| s.invoke_build(*name, args, handler, "Part", growth, None));
        match (result, failed) {
            (Ok(Built::Return(value)), super::super::machine::settled::Selection::Failed) => {
                Ok(Built::Failed(value))
            }
            (result, _) => result,
        }
    }

    #[inline(always)]
    fn invoke_build(
        &mut self,
        name: Symbol,
        args: &SharedArgs,
        handler: Option<BuiltinFn>,
        label: &'static str,
        growth: crate::runtime::MemoryGrowthContract,
        proof: Option<BuildProof>,
    ) -> Result<Built, EvalError> {
        let handler = handler.ok_or_else(|| error("missing VM build handler"))?;
        let projection = self.builtin_memory_projection_count.get();
        let result = match proof {
            Some(proof) if crate::runtime::profiling::lexical_profile_enabled() => {
                self.profile_build_leaf(handler, name, args, proof)
            }
            Some(proof) => self.invoke_build_body(handler, name, args, proof),
            None => self.invoke_vm_handler(handler, name, args),
        };
        if crate::runtime::eval_dispatch::builtin_memory_growth_test_enabled() {
            self.validate_builtin_memory_growth_slow(label, growth, args, projection, &result);
        }
        result.map(Built::Return)
    }
}

pub(in crate::runtime::vm) fn observes_memory(name: Symbol) -> bool {
    name.is_system() && matches!(name.name(), "MemoryInUse" | "MaxMemoryUsed")
}

#[cfg(test)]
mod held_atom;
