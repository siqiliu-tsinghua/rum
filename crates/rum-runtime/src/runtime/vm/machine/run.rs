//! Checked VM turns and bounded runs within the current borrowed Code frame.
use super::instructions::operand_fault;
#[cfg(test)]
use super::probe;
use super::settled;
use super::{Machine, operand_start, pop, take};
use crate::runtime::arithmetic::parts::total_tail;
use crate::runtime::vm::bytecode::Instruction;
use crate::runtime::vm::control::CallComparison;
use crate::runtime::vm::dispatch::{admitted, admitted_symbol, dispatch};
use crate::runtime::vm::feedback::Step;
use crate::runtime::vm::frames::Frame;
use crate::runtime::vm::guest::{self, Op};
use crate::runtime::vm::resources::{poll_guest, poll_interrupt};
use crate::runtime::vm::trace::{at_path, pass, pass_at_depth};
use crate::runtime::vm::{error, profile, scope};
use crate::runtime::{
    EvalError, Session, expr_as_symbol, is_system_symbol_name, system_expr, truthiness_symbol,
};
use rum_core::{Atom, Expr, Symbol};
use std::ops::ControlFlow::{self, Break, Continue};

impl Machine {
    fn literal_stable(s: &mut Session, value: &Expr) -> bool {
        match value {
            Expr::Atom(Atom::Symbol(name)) => s.symbol_is_atom_evaluation_stable(name),
            Expr::Atom(_) => true,
            Expr::Call { .. } => guest::hostable_call_is_stable(s, value),
        }
    }

    // Change interpreters only between turns. Leaving a failed demand does
    // not retain a native interpreter frame or consume another guest poll.
    #[inline(always)]
    pub(super) fn run(
        &mut self,
        session: &mut Session,
        active: usize,
        profile: &mut profile::Active,
    ) -> Result<Expr, EvalError> {
        loop {
            let interval = match self.turns::<false>(session, active, profile, false)? {
                Break(value) => return Ok(value),
                Continue(interval) => interval,
            };
            if let Break(value) = self.turns::<true>(session, active, profile, interval)? {
                return Ok(value);
            }
        }
    }

    #[inline(always)]
    fn poll_turn(&mut self, session: &mut Session) -> Result<bool, EvalError> {
        #[cfg(test)]
        {
            probe::record(probe::Event::Turn);
            probe::observe_turn(self, session)?;
        }
        let output_interval = poll_guest(session)?;
        session.enforce_active_time_limit()?;
        Ok(output_interval)
    }

    fn turns<const TRACKED: bool>(
        &mut self,
        session: &mut Session,
        active: usize,
        profile: &mut profile::Active,
        interval: bool,
    ) -> Result<ControlFlow<Expr, bool>, EvalError> {
        let mut already_polled = TRACKED.then_some(interval);
        if session.has_up_value_definitions && !guest::supported_upvalues(session) {
            return Err(error("unsupported session upvalues"));
        }
        // Start a new validation interval on every wake, including a thread handoff.
        let mut checked = None;
        let stack_enclosing = super::super::resources::enclosing_guest();
        let mut native_stack_limit = session.resource_limits.native_stack_limit;
        let mut native_frames =
            super::super::resources::native_frames_limit(native_stack_limit, stack_enclosing);
        'turn: while !self.frames.is_empty() {
            let output_interval = if let Some(previous) = already_polled.take() {
                previous
            } else {
                if TRACKED && self.release_spent() {
                    return Ok(Continue(false));
                }
                self.poll_turn(session)?
            };
            if let Some(state) = &self.state {
                if !TRACKED && state.settled.is_some() && !self.release_spent() {
                    return Ok(Continue(output_interval));
                }
                self.finish_levels(session)?;
            }
            if session.resource_limits.native_stack_limit != native_stack_limit {
                native_stack_limit = session.resource_limits.native_stack_limit;
                native_frames = super::super::resources::native_frames_limit(
                    native_stack_limit,
                    stack_enclosing,
                );
            }
            self.check_stack_run(session, stack_enclosing, native_frames)?;
            let stamp = crate::runtime::vm::bytecode::Stamp::new(session);
            if checked != Some(stamp) {
                self.recheck_callers(session)?;
                checked = Some(stamp);
            }
            if let Some(Frame::Literal(slot)) = self.frames.last_mut() {
                if let Some((name, head, args)) = guest::take_user_operand(slot) {
                    if TRACKED {
                        settled::guards::requested(
                            &mut self.state,
                            self.frames.len(),
                            &Expr::Call {
                                head: head.clone(),
                                args: args.clone(),
                            },
                        );
                    }
                    if self.issue_operand15(session, name, &args, profile)? {
                        continue;
                    }
                    // Replace the unissued frame at the same checked turn. A newly
                    // armed meter, monitor or debugger must see the ordinary block.
                    self.pop_frame();
                    self.push_expression_compiled(session, Expr::Call { head, args }, false)?;
                }
            }
            if session.current_memory_limit.is_some() {
                self.charge_active(session, active)?;
            } else if self
                .state
                .as_mut()
                .is_some_and(|st| st.meter.take().is_some())
            {
                session.set_vm_active_bytes(active);
            }
            if self.program.tracing && self.dispatch_monitor_event(session)? {
                continue;
            }
            let depth = self.frames.len();
            if self.program.profile.is_some() {
                profile.close(depth, profile::End::Next, None);
            }
            let (frame, parents) = self
                .frames
                .split_last_mut()
                .ok_or_else(|| error("missing current frame"))?;
            let code = match frame {
                Frame::Literal(slot) => {
                    if slot.is_some() && session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    if let Some(value) = slot.take() {
                        if TRACKED {
                            settled::guards::evaluating(&mut self.state, depth, &value);
                            settled::pending(&mut self.state, depth, self.values.len());
                        }
                        // A symbol's or inert datum's stability was adjudged
                        // when the frame was pushed; a host API (install an own
                        // value, set a context symbol) can reverse it while the
                        // machine is parked. Recheck as the compiled path does.
                        if !Self::literal_stable(session, &value) {
                            // Re-enter the normal path; the empty literal frame
                            // still yields its return boundary behind the result.
                            self.push_expression(session, value, false)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                            continue;
                        }
                        self.values.push(value);
                    } else {
                        self.pop_frame();
                    }
                    continue;
                }
                Frame::Each(each) => {
                    if let Some(code) =
                        each.advance(session, &mut self.values, &mut self.program, parents.last())?
                    {
                        if TRACKED {
                            settled::callback(
                                &mut self.state,
                                depth,
                                each,
                                self.values.len(),
                                true,
                            );
                        }
                        self.push_frame(Frame::Code(code));
                        if TRACKED {
                            self.settle_operands();
                        }
                    } else {
                        if TRACKED {
                            settled::callback(
                                &mut self.state,
                                depth,
                                each,
                                self.values.len(),
                                false,
                            );
                        }
                        self.pop_frame();
                    }
                    continue;
                }
                Frame::NativeReturn(slot) => {
                    slot.check_operand(self.values.len())?;
                    if slot.stops_child() {
                        if TRACKED && slot.calling() {
                            settled::discard(&mut self.state, slot.base);
                        }
                        return pop(&mut self.values, slot.base).map(Break);
                    }
                    let result = pop(&mut self.values, slot.base)?;
                    let result = slot.finish(session, result)?;
                    self.pop_frame();
                    self.values.push(result);
                    continue;
                }
                Frame::Feedback(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    #[cfg(test)]
                    let listener = session.vm_event_key(f.name);
                    if TRACKED {
                        settled::reply(&mut self.state, depth, f, &self.values);
                    }
                    let step = f.advance(session, &mut self.values)?;
                    if TRACKED {
                        settled::feedback(&mut self.state, depth, f, &step);
                    }
                    match Self::after_advance(
                        session,
                        step,
                        parents,
                        &self.program.blocks,
                        stamp,
                        #[cfg(test)]
                        listener,
                    )? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            if TRACKED {
                                settled::guards::evaluating(&mut self.state, depth, &expr);
                            }
                            self.push_expression(session, expr, false)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        Step::Return(value) => {
                            self.pop_frame();
                            self.values.push(value);
                        }
                    }
                    continue;
                }
                Frame::Prepared(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    let updates = if TRACKED {
                        f.forward(&mut self.state, depth, &self.values)
                    } else {
                        None
                    };
                    let step = f.advance(
                        updates,
                        session,
                        &mut self.values,
                        self.program.profile.as_ref().map(|_| profile.turn(depth)),
                    )?;
                    match Self::after_advance(
                        session,
                        step,
                        parents,
                        &self.program.blocks,
                        stamp,
                        #[cfg(test)]
                        f.listener,
                    )? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            if TRACKED {
                                settled::guards::evaluating(&mut self.state, depth, &expr);
                            }
                            if let Some(plan) = f.take_read() {
                                self.resume_prepared(session, expr, Some(plan), active, profile)?;
                            } else {
                                self.push_expression(session, expr, false)?;
                            }
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        Step::Return(value) => {
                            let apply = f.apply.take();
                            let original = f.original.take();
                            self.pop_frame();
                            if self.program.profile.is_some() {
                                profile.returned(depth, None);
                            }
                            if let Some(app) = apply {
                                let origin = TRACKED.then(|| (self.values.len(), value.clone()));
                                self.prepared_application(session, app, value, profile)?;
                                if let Some((slot, call)) = origin {
                                    self.forward_application(depth, slot, call);
                                }
                            } else if let Some(call) = original {
                                self.finish_prepared_call::<TRACKED>(session, &call, value)?;
                            } else {
                                self.values.push(value);
                            }
                        }
                    }
                    continue;
                }
                Frame::Reconstruct(cursor) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    #[cfg(test)]
                    let listener = cursor.origin.and_then(|n| session.vm_event_key(n));
                    // A live definition scan may end at the same observational
                    // leaf as direct Build. Sample before popping the scan.
                    let sample = cursor.observes_memory() && session.current_memory_limit.is_none();
                    let (cursor, parents) = if sample {
                        session.set_vm_active_bytes(active.saturating_add(self.payload_bytes()));
                        let Some((Frame::Reconstruct(cursor), parents)) =
                            self.frames.split_last_mut()
                        else {
                            return Err(error("missing observed definition cursor"));
                        };
                        (cursor, parents)
                    } else {
                        (cursor, parents)
                    };
                    if TRACKED {
                        cursor.rewrite_origins(&mut self.state, session, depth, &self.values);
                        if let Some((rhs, bindings, slot)) = cursor.selected_binding(&self.values) {
                            settled::guards::selected(&mut self.state, depth);
                            settled::matched(&mut self.state, depth, slot, rhs, bindings);
                        }
                    }
                    let schedule = if TRACKED {
                        cursor.match_turn(session, &mut self.state, depth, self.values.len())
                    } else {
                        None
                    };
                    let step = cursor.advance_turn::<TRACKED>(
                        session,
                        &mut self.values,
                        &mut self.state,
                        parents,
                        &self.program,
                        self.program.profile.as_ref().map(|_| profile.turn(depth)),
                    );
                    if sample {
                        session.set_vm_active_bytes(active);
                    }
                    let step = step?;
                    if let Some(schedule) = schedule {
                        cursor.matched_turn(&mut self.state, depth, schedule);
                    }
                    match Self::after_advance(
                        session,
                        step,
                        parents,
                        &self.program.blocks,
                        stamp,
                        #[cfg(test)]
                        listener,
                    )? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            if TRACKED {
                                settled::guards::evaluating(&mut self.state, depth, &expr);
                            }
                            if cursor.resuming_prepared_call() {
                                self.resume_prepared(session, expr, None, active, profile)?;
                            } else if let Some(scope) = cursor.option_scope.take() {
                                session.option_value_scopes.push(scope);
                                session.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::OptionValueScopes);
                                self.scope_step(
                                    session,
                                    scope::Next::Eval(expr, scope::Phase::PopOptions),
                                )?;
                            } else {
                                self.push_expression(session, expr, false)?;
                            }
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        Step::Return(value) => {
                            if TRACKED {
                                settled::guards::declined(
                                    &mut self.state,
                                    session,
                                    depth,
                                    self.values.len(),
                                    &value,
                                );
                                settled::restore_arguments(
                                    &mut self.state,
                                    depth,
                                    self.values.len(),
                                );
                            }
                            if self.program.profile.is_some() {
                                profile.returned(depth, None);
                            }
                            let next = cursor.finish_exception(session, &value);
                            let application = cursor.application.take();
                            self.pop_frame();
                            self.active_evaluations.leave(self.frames.len());
                            if let Some(app) = application {
                                let origin = TRACKED.then(|| (self.values.len(), value.clone()));
                                self.apply_callable(session, *app, value)?;
                                if let Some((slot, call)) = origin {
                                    self.forward_application(depth, slot, call);
                                }
                            } else if let Some(next) = next {
                                self.scope_step(session, next?)?;
                            } else {
                                self.values.push(value);
                            }
                        }
                    }
                    continue;
                }
                Frame::Library(cursor) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    #[cfg(test)]
                    let listener = session.vm_event_key(cursor.origin);
                    if TRACKED {
                        if let Some(slot) = cursor.consumes_reply() {
                            settled::discard(&mut self.state, slot);
                        }
                    }
                    let step = cursor.advance(session, &mut self.values, &mut self.state, depth)?;
                    if TRACKED && matches!(step, Step::Evaluate(_)) {
                        settled::scan(&mut self.state, depth, self.values.len());
                    }
                    match Self::after_advance(
                        session,
                        step,
                        parents,
                        &self.program.blocks,
                        stamp,
                        #[cfg(test)]
                        listener,
                    )? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            if TRACKED {
                                settled::guards::evaluating(&mut self.state, depth, &expr);
                            }
                            self.push_expression(session, expr, false)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        Step::Return(value) => {
                            if TRACKED {
                                settled::select(&mut self.state, depth, self.values.len());
                            }
                            self.pop_frame();
                            self.values.push(value);
                        }
                    }
                    continue;
                }
                Frame::Scope(scope) => {
                    // Leave the scope and its literal intact across an instruction pause.
                    let value = if let Some(expr) = scope.pending.as_ref() {
                        if session.engine.pause_before_instruction() {
                            return Err(EvalError::VmPaused);
                        }
                        #[cfg(test)]
                        let mut noted = false;
                        if TRACKED {
                            settled::guards::evaluating(&mut self.state, depth, expr);
                            settled::pending(&mut self.state, depth, self.values.len());
                        }
                        let mut own_value = None;
                        if let Expr::Atom(Atom::Symbol(name)) = expr {
                            if !name.is_system()
                                && matches!(&scope.phase, scope::Phase::Iterator(iter) if iter.hosts_symbol_body(*name))
                            {
                                own_value =
                                    guest::direct_own_value_atom(session, *name, &self.program);
                            }
                        }
                        let initial_stable =
                            own_value.is_none() && Self::literal_stable(session, expr);
                        #[cfg(test)]
                        let stable = if initial_stable {
                            noted = session.vm_hosted_entry(scope)?;
                            if noted {
                                Self::check_waiting(parents, &self.program.blocks, session)?;
                                Self::literal_stable(session, expr)
                            } else {
                                initial_stable
                            }
                        } else {
                            initial_stable
                        };
                        #[cfg(not(test))]
                        let stable = initial_stable;
                        #[cfg(test)]
                        if own_value.is_some() && !noted {
                            noted = session.vm_hosted_entry(scope)?;
                            if noted {
                                Self::check_waiting(parents, &self.program.blocks, session)?;
                                own_value = if let Expr::Atom(Atom::Symbol(name)) = expr {
                                    if !name.is_system()
                                        && matches!(&scope.phase, scope::Phase::Iterator(iter) if iter.hosts_symbol_body(*name))
                                    {
                                        guest::direct_own_value_atom(session, *name, &self.program)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };
                            }
                        }
                        if own_value.is_none() && !stable {
                            let Some(expr) = scope.pending.take() else {
                                return Err(error("missing scope delivery"));
                            };
                            self.push_scope_code(session, expr)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                            #[cfg(test)]
                            if noted {
                                if let Some(Frame::Code(code)) = self.frames.last_mut() {
                                    code.entry_noted = true;
                                }
                            }
                            continue;
                        }
                        if self.values.len() != scope.base {
                            return Err(error("invalid scope return slot"));
                        }
                        // Borrow the resident body until a real transition takes
                        // it. An interior Do still rechecks stability, admission
                        // and (for a named iterator) the binding on every trip.
                        if let scope::Phase::Iterator(iter) = &mut scope.phase {
                            #[cfg(test)]
                            if iter.awaiting_body() {
                                self.program.body_deliveries += 1;
                            }
                            enum Trip {
                                Counted,
                                Named,
                            }
                            let trip = match expr {
                                Expr::Call { .. } => (guest::unobserved(&self.program, session)
                                    && iter.named_list_due(expr))
                                .then_some(Trip::Named),
                                Expr::Atom(Atom::Symbol(name)) if own_value.is_some() => {
                                    if iter.counted_symbol_trip_due(*name) {
                                        Some(Trip::Counted)
                                    } else {
                                        iter.named_symbol_trip_due(*name).then_some(Trip::Named)
                                    }
                                }
                                Expr::Atom(_) => {
                                    if iter.interior_trip_due(expr) {
                                        Some(Trip::Counted)
                                    } else {
                                        iter.named_trip_due(expr).then_some(Trip::Named)
                                    }
                                }
                            };
                            if let Some(trip) = trip {
                                let advanced =
                                    Self::literal_rearm_admitted(&mut self.program, session)
                                        && match trip {
                                            Trip::Counted => {
                                                iter.advance_interior();
                                                true
                                            }
                                            Trip::Named => iter.rearm_known_named(session),
                                        };
                                if advanced {
                                    #[cfg(test)]
                                    {
                                        self.program.interior_advances += 1;
                                    }
                                    continue;
                                }
                            }
                        }
                        let Some(body) = scope.pending.take() else {
                            return Err(error("missing scope delivery"));
                        };
                        own_value.unwrap_or(body)
                    } else {
                        let value = pop(&mut self.values, scope.base)?;
                        if self.values.len() != scope.base {
                            return Err(error("invalid scope return slot"));
                        }
                        value
                    };
                    let Some(Frame::Scope(mut scope)) = self.pop_frame() else {
                        return Err(error("missing scope frame"));
                    };
                    let phase = std::mem::replace(&mut scope.phase, scope::Phase::Tail);
                    if self.program.profile.is_some() && matches!(phase, scope::Phase::Catch(..)) {
                        profile.catch_resume(session, depth - 1, None);
                    }
                    if self.program.profile.is_some() && matches!(phase, scope::Phase::PopOptions) {
                        profile.turn(depth).finish_definition();
                    }
                    let delivery = TRACKED.then(|| settled::Delivery::from_phase(&phase));
                    if let Some(d) = &delivery {
                        d.before(&mut self.state, depth, self.values.len(), &phase);
                    }
                    let harvest = if TRACKED && matches!(phase, scope::Phase::Sow(_)) {
                        self.before_sow(session, depth)
                    } else {
                        None
                    };
                    let declined = TRACKED
                        && matches!(
                            phase,
                            scope::Phase::OwnGuard(..) | scope::Phase::ScalarGuard(..)
                        )
                        && !is_system_symbol_name(&value, "True");
                    if TRACKED && matches!(phase, scope::Phase::Bound(_)) {
                        settled::guards::close_scope(&mut self.state, session, depth);
                    }
                    let step = phase.resume(session, Ok(value), self)?;
                    if let Some(delivery) = delivery {
                        if let scope::Next::Eval(expr, _) = &step {
                            settled::guards::evaluating(&mut self.state, depth, expr);
                        }
                        delivery.resume(&mut self.state, depth, self.values.len(), &step);
                        if declined {
                            if let scope::Next::Return(value) = &step {
                                settled::guards::declined(
                                    &mut self.state,
                                    session,
                                    depth,
                                    self.values.len(),
                                    value,
                                );
                            }
                        }
                        if matches!(step, scope::Next::Return(_)) {
                            if let Some(h) = harvest {
                                h.finish(&mut self.state, session, depth, self.values.len());
                            }
                        }
                    }
                    self.scope_step(session, step)?;
                    if TRACKED && self.frames.len() >= depth {
                        self.settle_scope(depth);
                    }
                    continue;
                }
                Frame::GuardedScalar(_) if !self.program.scalar_observed(session) => {
                    self.guarded_scalar_turn(session, profile)?;
                    continue;
                }
                Frame::GuardedScalar(_) => frame.scalar_code(&mut self.program)?,
                Frame::Code(code) => code,
            };
            let block = &self.program.blocks[code.block];
            if self.program.profile.is_some() {
                profile.complete_pass(depth, code.pc);
            }
            let completion = block.completions.get(code.next_completion);
            if let Some((start, end, source)) = completion {
                if *end <= code.pc {
                    code.next_completion += 1;
                    if *end == code.pc && *start <= code.last_pc && code.last_pc < *end {
                        let result = self
                            .values
                            .last()
                            .ok_or_else(|| error("missing completed expression"))?;
                        // A compound-head call is never cache-stable. An
                        // unchanged answer is already its fixed point.
                        if matches!(result, Expr::Call {head,..} if matches!(head.as_ref(), Expr::Call {..}))
                            && code.locals.is_empty()
                            && result == &source.expr
                        {
                            continue;
                        }
                        let stable = guest::stable_data(session, result)
                            || session.cached_expr_is_evaluation_stable(result);
                        if self.program.tracing
                            || !stable
                            || code.passes >= session.resource_limits.evaluation_pass_limit
                        {
                            let source = source.instantiate(&code.locals);
                            let value = pop(&mut self.values, code.base)?;
                            self.finish_call::<TRACKED>(session, &source, value)?;
                        } else if code.pc == block.len()
                            && code.next_completion == block.completions.len()
                            && session.current_memory_limit.is_none()
                            && self.program.profile.is_none()
                            && matches!(block.last(), Some(Instruction::Guest(Op::Primitive(name, _))
                                | Instruction::Plus(name, _))
                                if matches!(&source.expr, Expr::Call {head,..} if expr_as_symbol(head) == Some(name)))
                        {
                            // Keep the original terminal primitive's return turn.
                            // There is no outer completion or instruction left,
                            // and this unmetered stable answer cannot revisit.
                            let (base, block) = (code.base, code.block);
                            if TRACKED {
                                self.forget_frame(depth);
                            }
                            self.return_block(base, block, profile)?;
                        }
                    }
                    continue;
                }
            }
            let pass_limit = session.resource_limits.evaluation_pass_limit;
            if code.passes >= pass_limit {
                code.check_compact_pass(block, &self.values, pass_limit)?;
            }
            if code.pc >= block.len() {
                let (base, block) = (code.base, code.block);
                if TRACKED {
                    self.forget_frame(depth);
                }
                self.return_block(base, block, profile)?;
                continue;
            }
            if session.engine.pause_before_instruction() {
                return Err(EvalError::VmPaused);
            }
            let base = code.base;
            let values = &mut self.values;
            let mut end = block.len();
            let mut offset = 0;
            // Frame-producing arms end the borrow here. Push their result
            // at one outer edge, sharing the large Frame return slot.
            let next_frame = loop {
                #[cfg(test)]
                if code.pc == 0 {
                    block.check_issue(session, code.pc)?;
                    session.vm_code_entry(code, parents, &self.program.blocks)?;
                    if let Some((watched, _, entries)) = &mut self.program.observed_body {
                        *entries += usize::from(block.root.as_ref() == Some(watched));
                    }
                }
                let forwarded = if TRACKED {
                    settled::forwarded(&mut self.state, session, depth, block, code.pc)
                } else {
                    None
                };
                let redirect = if let Some(plan) = &self.program.profile {
                    if code.pc == 0 {
                        if let Some(Frame::Scope(scope)) = parents.last() {
                            profile.scope_child(session, depth, &scope.phase);
                        }
                    }
                    profile.instruction(session, plan, code, block, depth, forwarded)?
                } else {
                    block.check_issue_at(session, code.pc, stamp)?
                };
                if let Some(plan) = redirect {
                    use crate::runtime::vm::bytecode::Redirect;
                    code.issue_cold(session, offset)?;
                    let call = match plan {
                        Redirect::Completion(i) => {
                            let (_, end, source) = &block.completions[i];
                            code.pc = *end;
                            code.next_completion = i + 1;
                            source.instantiate(&code.locals)
                        }
                        Redirect::Map(expr, end) => {
                            code.pc = end;
                            crate::runtime::vm::control::Held::instantiate_source(
                                expr,
                                &block.parameters,
                                &code.locals,
                            )
                        }
                    };
                    self.push_expression_compiled(session, call, false)?;
                    continue 'turn;
                }
                if forwarded.is_some() && settled::skip(&mut self.state, depth, block, code, values)
                {
                    continue 'turn;
                }
                let instruction = &block[code.pc];
                if TRACKED {
                    settled::guards::issuing(
                        &mut self.state,
                        session,
                        parents,
                        &self.program,
                        code,
                        instruction,
                        values,
                    );
                }
                match instruction {
                    Instruction::Guest(op) => match op {
                        Op::Literal(held) => {
                            if TRACKED {
                                settled::held(&mut self.state, depth, code.pc, held, values.len());
                            }
                            if code.locals.is_empty() {
                                code.issue();
                                values.push(held.expr.clone());
                            } else {
                                code.issue_cold(session, offset)?;
                                values.push(held.instantiate(&code.locals));
                                continue 'turn;
                            }
                        }
                        Op::FinishCall(held) => {
                            if !self.program.tracing
                                && code.passes < session.resource_limits.evaluation_pass_limit
                                && values.len() > base
                                && matches!(
                                    values.last(),
                                    Some(Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                                )
                            {
                                code.issue();
                            } else {
                                code.issue_cold(session, offset)?;
                                let result = pop(values, base)?;
                                // Input, debugger stops and native loans project levels into
                                // State, which survives even a lone-machine wake.
                                if block.template_tag.is_some()
                                    && self.state.is_none()
                                    && stack_enclosing == 0
                                {
                                    if let Some(proof) = self.program.compare_template_call(
                                        session,
                                        block,
                                        &code.locals,
                                        held,
                                        &result,
                                    ) {
                                        #[cfg(test)]
                                        crate::runtime::vm::control::tests::note_proof(&proof);
                                        self.finish_call::<TRACKED>(session, proof, result)?;
                                        continue 'turn;
                                    }
                                }
                                // With no locals, instantiate would only clone held.expr.
                                // Once compared, only tracing needs the actual source.
                                if code.locals.is_empty() && !self.program.tracing {
                                    let proof = CallComparison::compare(&held.expr, &result);
                                    self.finish_call::<TRACKED>(session, proof, result)?;
                                } else {
                                    let before = held.instantiate(&code.locals);
                                    self.finish_call::<TRACKED>(session, &before, result)?;
                                }
                                continue 'turn;
                            }
                        }
                        Op::Function(held) => {
                            code.issue_cold(session, offset)?;
                            let name = Symbol::system("Function");
                            if block.guards.needs_replan(session, &name) {
                                // No constructor operand has run. Recompile
                                // the whole constructor under its live ABI.
                                let call = held.instantiate(&code.locals);
                                if matches!(block.get(code.pc), Some(Instruction::TracePass(_))) {
                                    code.pc += 1;
                                }
                                if TRACKED {
                                    settled::held(
                                        &mut self.state,
                                        depth,
                                        code.last_pc,
                                        held,
                                        values.len(),
                                    );
                                }
                                self.push_expression_compiled(session, call, false)?;
                                if TRACKED {
                                    self.settle_operands();
                                }
                                continue 'turn;
                            }
                            let result = match admitted_symbol(session, name)? {
                                Ok(_) => {
                                    if TRACKED {
                                        settled::held(
                                            &mut self.state,
                                            depth,
                                            code.last_pc,
                                            held,
                                            values.len(),
                                        );
                                    }
                                    if self.program.profile.is_some() {
                                        if let Expr::Call { args, .. } = &held.expr {
                                            profile.admitted(
                                                session,
                                                depth,
                                                name,
                                                args.len(),
                                                true,
                                            );
                                        }
                                    }
                                    held.instantiate(&code.locals)
                                }
                                Err(denied) => denied,
                            };
                            values.push(result);
                            continue 'turn;
                        }
                        Op::LiteralFold(held, body) => {
                            code.issue_cold(session, offset)?;
                            break code.literal_fold(
                                session,
                                held,
                                *body,
                                values,
                                self.program.profile.as_ref().map(|_| profile.turn(depth)),
                            )?;
                        }
                        Op::Feedback(name, n, body) => {
                            code.issue_cold(session, offset)?;
                            let out = values.len().saturating_sub(*n);
                            let result = code.feedback(
                                session,
                                *name,
                                *n,
                                *body,
                                values,
                                self.program.profile.as_ref().map(|_| profile.turn(depth)),
                            )?;
                            if TRACKED {
                                settled::feedback_arguments(
                                    &mut self.state,
                                    depth + 1,
                                    out,
                                    *n,
                                    result.as_ref(),
                                );
                            }
                            break result;
                        }
                        Op::Prepared(held) => {
                            code.issue_cold(session, offset)?;
                            let call = held.instantiate(&code.locals);
                            if TRACKED {
                                settled::prepare(
                                    &mut self.state,
                                    depth,
                                    code.last_pc,
                                    held,
                                    values.len(),
                                );
                            }
                            self.prepared_call(
                                session,
                                call,
                                self.program.profile.as_ref().map(|_| profile.turn(depth)),
                            )?;
                            continue 'turn;
                        }
                        Op::UserCall(name, n) => {
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, *n)?;
                            let out = values.len();
                            if TRACKED {
                                let head = Expr::Atom(Atom::Symbol(*name));
                                settled::inline_arguments(
                                    &mut self.state,
                                    session,
                                    out,
                                    &head,
                                    &args,
                                );
                            }
                            self.user_call(session, *name, guest::user_arguments(args), profile)?;
                            if TRACKED {
                                self.bind_result(depth, out, out);
                            }
                            continue 'turn;
                        }
                        Op::Stack => {
                            code.issue_cold(session, offset)?;
                            let value = match admitted(session, "Stack")? {
                                Ok(_) => {
                                    if self.program.profile.is_some() {
                                        profile.admitted(
                                            session,
                                            depth,
                                            Symbol::system("Stack"),
                                            0,
                                            true,
                                        );
                                    }
                                    self.guest_stack(session)
                                }
                                Err(denied) => denied,
                            };
                            self.values.push(value);
                            continue 'turn;
                        }
                        Op::Defaults(n) => {
                            code.issue_cold(session, offset)?;
                            let args = guest::user_arguments(take(values, base, *n)?);
                            if TRACKED {
                                settled::pack(&mut self.state, values.len(), &args, false, false);
                                settled::to_scan(&mut self.state, depth + 1, values.len());
                            }
                            self.scan_definitions(session, system_expr("Default"), args)?;
                            continue 'turn;
                        }
                        Op::Primitive(name, n) => {
                            code.issue_cold(session, offset)?;
                            if let Some(args) =
                                guest::literal_operands(completion, code.pc, *name, *n)
                                    .filter(|_| session.current_memory_limit.is_none())
                            {
                                let start = operand_start(values.len(), base, *n)
                                    .ok_or_else(|| error("missing operands"))?;
                                if TRACKED {
                                    settled::discard(&mut self.state, start);
                                }
                                values.truncate(start);
                                let args = args.clone();
                                self.publish_output_caller(session, *name);
                                let value = dispatch(session, *name, args)?;
                                self.values.push(value);
                                continue 'turn;
                            }
                            let args = take(values, base, *n)?;
                            if TRACKED && matches!(name.name(), "Plus" | "Times" | "Power") {
                                self.calculation(session, *name, args, profile)?;
                                continue 'turn;
                            }
                            if TRACKED {
                                if name.is_system_name("Throw") && matches!(args.len(), 1 | 2) {
                                    settled::transfer(&mut self.state, values.len());
                                } else if name.is_system_name("Identity") && args.len() == 1 {
                                    // The sole argument is the answer.
                                } else if name.is_system_name("Association") {
                                    settled::pack(
                                        &mut self.state,
                                        values.len(),
                                        &args,
                                        false,
                                        false,
                                    );
                                } else {
                                    settled::dispatch(
                                        &mut self.state,
                                        depth,
                                        values.len(),
                                        *name,
                                        &args,
                                    );
                                }
                            }
                            if !block.guards.current(session)
                                && name.is_system_name("Print")
                                && block.guards.needs_replan(session, name)
                            {
                                // Only compact literal Print has no replan
                                // range. Holds do not change scalar literals,
                                // but normalization still needs live attributes.
                                let attrs = session.attribute_set_for_symbol(name);
                                let head = Expr::Atom(Atom::Symbol(*name));
                                let args =
                                    session.normalize_call_args_shared(&head, args.into(), attrs);
                                self.build(session, *name, attrs, args, None, profile)?;
                            } else {
                                self.primitive(session, *name, args, profile)?;
                            }
                            continue 'turn;
                        }
                        Op::Apply(n) => {
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, *n)?;
                            let function = pop(values, base)?;
                            let out = values.len();
                            if TRACKED {
                                settled::inline_arguments(
                                    &mut self.state,
                                    session,
                                    out + 1,
                                    &function,
                                    &args,
                                );
                            }
                            self.apply_inline(session, function, args, profile)?;
                            if TRACKED {
                                self.bind_result(depth, out + 1, out);
                            }
                            continue 'turn;
                        }
                        Op::PrepareArguments(source, end) => {
                            code.issue_cold(session, offset)?;
                            if values
                                .last()
                                .and_then(expr_as_symbol)
                                .is_some_and(Symbol::is_system)
                            {
                                let head = pop(values, base)?;
                                let call = code.redirect_build(source, *end, head)?;
                                if TRACKED {
                                    settled::redirect(
                                        &mut self.state,
                                        depth,
                                        block,
                                        code.last_pc,
                                        *end,
                                    );
                                    settled::held(
                                        &mut self.state,
                                        depth,
                                        code.last_pc,
                                        source,
                                        values.len(),
                                    );
                                }
                                self.push_call_stage(session, call)?;
                                if TRACKED {
                                    self.settle_operands();
                                }
                                continue 'turn;
                            }
                            #[cfg(test)]
                            let listener = block
                                .callback_apply
                                .filter(|(pc, _)| *pc == code.last_pc)
                                .map(|(_, key)| key);
                            let prepared = code.prepare_arguments(
                                session,
                                source,
                                *end,
                                values,
                                #[cfg(test)]
                                listener,
                            )?;
                            if self.program.profile.as_ref().is_some_and(|plan| {
                                prepared.is_some()
                                    && matches!(&source.expr, Expr::Call { args, .. } if !args.is_empty())
                                    && plan.transfers_arguments(code.block, code.last_pc + 1, *end)
                            })
                            {
                                profile.application_arguments(session, depth + 1);
                            }
                            if TRACKED && prepared.is_some() {
                                settled::redirect(
                                    &mut self.state,
                                    depth,
                                    block,
                                    code.last_pc,
                                    *end,
                                );
                                settled::prepare(
                                    &mut self.state,
                                    depth,
                                    code.last_pc,
                                    source,
                                    values.len(),
                                );
                            }
                            break prepared;
                        }
                        Op::Input(n) => {
                            code.issue_cold(session, offset)?;
                            if !session.queued_input_responses.is_empty() {
                                poll_interrupt(session)?;
                            }
                            let args = guest::user_arguments(take(values, base, *n)?);
                            if TRACKED {
                                settled::discard(&mut self.state, values.len());
                            }
                            let value = match admitted(session, "Input")? {
                                Ok(_) => {
                                    if self.program.profile.is_some() {
                                        // Input owns the parsed reply up to the instruction after ParseReply.
                                        profile.admitted_until(
                                            session,
                                            depth,
                                            profile::End::Pc(code.pc + 1),
                                            Symbol::system("Input"),
                                            args.len(),
                                            true,
                                        );
                                    }
                                    self.with_input(session, |s| s.vm_input_text(&args))?
                                }
                                Err(denied) => denied,
                            };
                            self.values.push(value);
                            continue 'turn;
                        }
                        Op::RuleAtKey(key) => {
                            code.issue_cold(session, offset)?;
                            let value = pop(values, base)?;
                            if TRACKED {
                                settled::child(&mut self.state, values.len(), 1);
                            }
                            values.push(Expr::call(system_expr("Rule"), vec![key.clone(), value]));
                            continue 'turn;
                        }
                        Op::ParseReply => {
                            code.issue_cold(session, offset)?;
                            let value = pop(values, base)?;
                            self.parse_reply(session, value)?;
                            continue 'turn;
                        }
                        Op::ResolveBuild(end) => {
                            code.issue_cold(session, offset)?;
                            let head = pop(values, base)?;
                            if let Some(expr) = code.resolve_build(session, block, *end, head)? {
                                if TRACKED {
                                    if let Some(Instruction::Guest(Op::FinishCall(source))) =
                                        block.get(end + 1)
                                    {
                                        settled::held(
                                            &mut self.state,
                                            depth,
                                            code.last_pc,
                                            source,
                                            values.len(),
                                        );
                                    }
                                }
                                self.push_call_stage(session, expr)?;
                                if TRACKED {
                                    self.settle_operands();
                                }
                            }
                            continue 'turn;
                        }
                        Op::Build(name, attrs, slots) => {
                            use crate::runtime::CallArgumentMode;
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, slots.len())?;
                            let out = values.len();
                            if TRACKED {
                                settled::build(
                                    &mut self.state,
                                    depth,
                                    out,
                                    *name,
                                    &args,
                                    slots,
                                    attrs.sequence_hold(),
                                );
                            }
                            if matches!(slots.as_slice(), [(CallArgumentMode::Hold, true)])
                                && self.can_finish_held_atom(session, *name, *attrs, &args)
                            {
                                self.complete_build(session, *name, args.into(), None)?;
                            } else {
                                let (args, restore) =
                                    session.build_arguments(*name, *attrs, args, slots)?;
                                self.build(session, *name, *attrs, args, restore, profile)?;
                            }
                            if TRACKED {
                                if self.frames.len() == depth {
                                    settled::select(&mut self.state, depth + 1, out);
                                } else {
                                    self.settle_operands();
                                }
                            }
                            continue 'turn;
                        }
                        Op::DispatchPrepared(name, splice, ordinary) => {
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, splice.len())?;
                            if TRACKED {
                                settled::dispatch(
                                    &mut self.state,
                                    depth,
                                    values.len(),
                                    *name,
                                    &args,
                                );
                            }
                            let args =
                                guest::dispatch_arguments(session, *name, args, splice, *ordinary);
                            let sow = TRACKED && name.is_system_name("Sow");
                            let name = *name;
                            let harvest = if sow {
                                self.before_sow(session, depth + 1)
                            } else {
                                None
                            };
                            self.dispatch_prepared(session, name, args, active, profile)?;
                            if TRACKED && self.frames.len() == depth {
                                if let Some(h) = harvest {
                                    h.finish(
                                        &mut self.state,
                                        session,
                                        depth + 1,
                                        self.values.len() - 1,
                                    );
                                }
                            }
                            if TRACKED && self.frames.len() > depth {
                                self.settle_scope(depth + 1);
                            }
                            continue 'turn;
                        }
                    },
                    Instruction::Push(value) => match value {
                        Expr::Atom(Atom::Symbol(name)) => {
                            code.issue_cold(session, offset)?;
                            if session.symbol_is_atom_evaluation_stable(name) {
                                values.push(value.clone());
                            } else {
                                self.push_unstable_symbol(session, *name)?;
                            }
                            continue 'turn;
                        }
                        Expr::Call { .. } => {
                            code.issue_cold(session, offset)?;
                            values.push(value.clone());
                            continue 'turn;
                        }
                        Expr::Atom(_) => {
                            code.issue();
                            values.push(value.clone());
                        }
                    },
                    Instruction::Local(slot) => {
                        code.issue();
                        let value = code.locals.get(*slot).ok_or_else(|| {
                            operand_fault(session, offset, "unbound lexical slot")
                        })?;
                        if TRACKED {
                            settled::local(&mut self.state, depth, *slot, values.len());
                        }
                        values.push(value.clone());
                    }
                    Instruction::LocalEval(slot) => {
                        code.issue_cold(session, offset)?;
                        let local = code.locals.get(*slot).cloned().ok_or_else(|| {
                            operand_fault(session, offset, "unbound lexical slot")
                        })?;
                        if let Expr::Atom(Atom::Symbol(name)) = local {
                            if session.symbol_is_atom_evaluation_stable(&name) {
                                values.push(Expr::Atom(Atom::Symbol(name)));
                            } else {
                                self.push_unstable_symbol(session, name)?;
                            }
                        } else {
                            if TRACKED {
                                settled::local(&mut self.state, depth, *slot, values.len());
                            }
                            self.push_expression(session, local, false)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        continue 'turn;
                    }
                    Instruction::Discard => {
                        code.issue();
                        if values.len() <= base {
                            return Err(operand_fault(session, offset, "missing operand"));
                        }
                        values.pop();
                        if TRACKED {
                            settled::discard(&mut self.state, values.len());
                        }
                    }
                    Instruction::Jump(dest) => {
                        code.issue();
                        code.pc = *dest;
                    }
                    Instruction::Branch(branch) => {
                        code.issue();
                        let condition = values
                            .last()
                            .filter(|_| values.len() > base)
                            .ok_or_else(|| operand_fault(session, offset, "missing operand"))?;
                        #[cfg(feature = "test-continuation-slots")]
                        {
                            use crate::runtime::vm::oracle::local_reader;
                            local_reader::consumed(local_reader::Reader::If(
                                code.block,
                                code.last_pc,
                            ));
                        }
                        match truthiness_symbol(condition) {
                            Some(truth) => {
                                values.pop();
                                if TRACKED {
                                    settled::discard(&mut self.state, values.len());
                                }
                                if !truth {
                                    code.pc = branch.when_false;
                                }
                            }
                            None => code.pc = branch.when_unknown,
                        }
                    }
                    Instruction::LogicOperand(logic, index, end) => {
                        code.issue();
                        let value = values.last().ok_or_else(|| {
                            operand_fault(session, offset, "missing logical operand")
                        })?;
                        if let Some(answer) = logic.short_circuit(value) {
                            let start =
                                operand_start(values.len(), base, index + 1).ok_or_else(|| {
                                    operand_fault(session, offset, "missing operands")
                                })?;
                            if TRACKED {
                                settled::discard(&mut self.state, start);
                            }
                            values.truncate(start);
                            values.push(answer);
                            code.pc = *end;
                        }
                    }
                    Instruction::List(name, n, splice) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *n)?;
                        if TRACKED {
                            settled::pack(&mut self.state, values.len(), &args, true, *splice);
                        }
                        let args = if *splice {
                            guest::list_arguments(args)
                        } else {
                            args
                        };
                        // Scalar literals never splice or thread, but Orderless
                        // can still change their order before definition lookup.
                        let head = Expr::Atom(Atom::Symbol(*name));
                        let args = match session.attributes.get(name) {
                            Some(attrs) => {
                                session.normalize_call_args_shared(&head, args.into(), *attrs)
                            }
                            None => args.into(),
                        };
                        if guest::may_have_tag(session, &args)
                            || session
                                .definitions
                                .get(name)
                                .is_some_and(|d| !d.down_values.is_empty())
                        {
                            if TRACKED {
                                settled::to_scan(&mut self.state, depth + 1, values.len());
                            }
                            self.scan_definitions(session, head, args)?;
                        } else {
                            values.push(Expr::call_with_shared_args(head, args));
                        }
                        continue 'turn;
                    }
                    Instruction::Plus(name, n) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *n)?;
                        if TRACKED {
                            self.calculation(session, *name, args, profile)?;
                        } else {
                            self.eager_primitive(session, *name, args, profile)?;
                        }
                        continue 'turn;
                    }
                    Instruction::Define(id) => {
                        code.issue_cold(session, offset)?;
                        self.define(
                            session,
                            *id,
                            self.program.profile.as_ref().map(|_| profile.turn(depth)),
                        )?;
                        continue 'turn;
                    }
                    Instruction::Call(name) => {
                        code.issue_cold(session, offset)?;
                        let name = *name;
                        let arg = pop(values, base)?;
                        let out = values.len();
                        self.call_unary(session, name, arg, profile)?;
                        if TRACKED {
                            self.bind_result(depth, out, out);
                        }
                        continue 'turn;
                    }
                    Instruction::Each(mode, body, path) => {
                        code.issue_cold(session, offset)?;
                        let admitted = self
                            .program
                            .profile
                            .as_ref()
                            .and_then(|p| p.guard_arity(code.block, code.last_pc))
                            .map(|arity| (profile.turn(depth), arity));
                        let result = code.each(session, *mode, *body, path, values, admitted)?;
                        if TRACKED {
                            settled::begin_each(
                                &mut self.state,
                                depth + 1,
                                values.len(),
                                code.last_pc,
                                result.is_some(),
                            );
                        }
                        break result;
                    }
                    Instruction::InputString(n) => {
                        code.issue_cold(session, offset)?;
                        if session.queued_input_responses.is_empty() {
                            poll_guest(session)?;
                        } else {
                            poll_interrupt(session)?;
                        }
                        let args = guest::user_arguments(take(values, base, *n)?);
                        if TRACKED {
                            settled::discard(&mut self.state, values.len());
                        }
                        let profiled = self.program.profile.is_some();
                        let value = self.with_input(session, |s| {
                            let name = Symbol::system("InputString");
                            let handler = match admitted_symbol(s, name)? {
                                Ok(handler) => handler,
                                Err(denied) => return Ok(denied),
                            };
                            if profiled {
                                profile.admitted(s, depth, name, args.len(), true);
                            }
                            s.invoke_vm_body(handler, name, &args)
                        })?;
                        self.values.push(value);
                        continue 'turn;
                    }
                    Instruction::Guard(name, end) => {
                        code.issue_cold(session, offset)?;
                        let admission = admitted_symbol(session, *name)?;
                        if admission.is_ok() {
                            if let Some(arity) = self
                                .program
                                .profile
                                .as_ref()
                                .and_then(|p| p.guard_arity(code.block, code.last_pc))
                            {
                                profile.admitted_until(
                                    session,
                                    depth,
                                    profile::End::Pc(*end),
                                    *name,
                                    arity,
                                    true,
                                );
                            }
                        }
                        match admission {
                            Err(denied) => {
                                if name.is_system_name("If") {
                                    pop(values, base)?;
                                    if TRACKED {
                                        settled::discard(&mut self.state, values.len());
                                    }
                                }
                                values.push(denied);
                                code.pc = *end;
                            }
                            Ok(handler) if session.vm_accounted_compound(*name) => {
                                let args = code.compound_arguments(session, block, *name)?;
                                code.pc = *end;
                                self.accounted_compound(session, *name, handler, args, active)?;
                            }
                            Ok(_) => (),
                        }
                        continue 'turn;
                    }
                    Instruction::Residual(held, index, end) => {
                        code.issue_cold(session, offset)?;
                        code.pc = *end;
                        let condition = pop(values, base)?;
                        let source = held.instantiate(&code.locals);
                        let Expr::Call { head, args } = &source else {
                            return Err(error("invalid held conditional"));
                        };
                        if TRACKED {
                            settled::child(&mut self.state, values.len(), *index);
                        }
                        if args[*index] == condition {
                            values.push(source);
                        } else {
                            let mut args = args.to_vec();
                            args[*index] = condition;
                            let residual = Expr::call(head.as_ref().clone(), args);
                            if self.program.tracing {
                                pass(session, &source, &residual);
                                code.pc += 1; // the residual's next pass has its own trace
                            }
                            self.push_expression(session, residual, true)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                        }
                        continue 'turn;
                    }
                    Instruction::EvaluateHeld(held, top) => {
                        code.issue_cold(session, offset)?;
                        let expr = held.instantiate(&code.locals);
                        if TRACKED {
                            settled::held(&mut self.state, depth, code.last_pc, held, values.len());
                        }
                        let top = *top;
                        self.push_expression(session, expr, top)?;
                        if TRACKED {
                            self.settle_operands();
                        }
                        continue 'turn;
                    }
                    Instruction::InvalidConditional(name, held) => {
                        code.issue_cold(session, offset)?;
                        let source = held.instantiate(&code.locals);
                        let Expr::Call { args, .. } = &source else {
                            return Err(error("invalid conditional diagnostic source"));
                        };
                        let mut args = args.to_vec();
                        if name.is_system_name("If") && !args.is_empty() {
                            args[0] = pop(values, base)?;
                            if TRACKED {
                                settled::child(&mut self.state, values.len(), 0);
                            }
                        }
                        // These arities only publish the canonical diagnostic. The
                        // native handler never visits a held operand on this path.
                        let value = dispatch(session, *name, args.into())?;
                        if value != source
                            && matches!(&value, Expr::Call { head, .. } if is_system_symbol_name(head, name.name()))
                        {
                            if self.program.tracing {
                                pass(session, &source, &value);
                                code.pc += 1;
                            }
                            self.push_expression(session, value, true)?;
                            if TRACKED {
                                self.settle_operands();
                            }
                        } else {
                            values.push(value);
                        }
                        continue 'turn;
                    }
                    Instruction::LogicResult(logic, count) => {
                        code.issue_cold(session, offset)?;
                        let operands = take(values, base, *count)?;
                        if TRACKED {
                            settled::logical(&mut self.state, values.len(), &operands, *logic);
                        }
                        values.push(logic.finish(operands));
                        continue 'turn;
                    }
                    Instruction::Total(count) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *count)?;
                        if TRACKED {
                            settled::discard(&mut self.state, values.len());
                        }
                        if let Err(denied) = admitted(session, "Total")? {
                            values.push(denied);
                        } else {
                            if self.program.profile.is_some() {
                                profile.admitted(
                                    session,
                                    depth,
                                    Symbol::system("Total"),
                                    args.len(),
                                    true,
                                );
                            }
                            if let Some(tail) = total_tail(&args) {
                                self.push_expression(session, tail, true)?;
                            } else {
                                values.push(Expr::call(system_expr("Total"), args));
                            }
                        }
                        continue 'turn;
                    }
                    Instruction::TracePass(path) => {
                        code.issue_cold(session, offset)?;
                        let source = code
                            .trace_source
                            .as_ref()
                            .ok_or_else(|| error("missing trace source"))?;
                        let value = values.last().ok_or_else(|| error("missing trace result"))?;
                        if !code.delegated || !path.is_empty() {
                            let before = at_path(source, path)?;
                            // A wait keeps the closed level's root live, so the
                            // session's stack is one longer than the caller's.
                            // Use the mark's own prefix when it proves the level;
                            // otherwise the session's own length stands.
                            let caller = self
                                .state
                                .as_ref()
                                .and_then(|state| state.returns.last())
                                .and_then(|mark| {
                                    mark.closing_prefix(
                                        depth - 1,
                                        code.pc,
                                        path.is_empty() && code.pc == block.len(),
                                    )
                                })
                                .filter(|&prefix| {
                                    session.evaluation_stack.len() == prefix + 1
                                        && session
                                            .evaluation_stack
                                            .last()
                                            .is_some_and(|entry| &entry.expr == before)
                                });
                            pass_at_depth(session, before, value, caller);
                        }
                        continue 'turn;
                    }
                    Instruction::Reject(message) => {
                        code.issue_cold(session, offset)?;
                        // A cached refusal is a decision, too. Never claim an
                        // old installation's diagnostic for a new binding.
                        if !block.guards.current(session) {
                            return Err(error("stale negative VM emission"));
                        }
                        return Err(EvalError::VmError(message.clone()));
                    }
                }
                // Only simple arms reach this edge. None can change frames, program
                // storage, or the limits. Check eligibility once, after the first one.
                #[cfg(test)]
                probe::after_simple(session, code.last_pc, offset, instruction);
                if offset == 0 {
                    if !block.operand_depths.is_empty()
                        || pass_limit <= 1
                        || session.current_time_deadline.is_some()
                        || session.current_memory_limit.is_some()
                        || self.program.tracing
                        || self.program.profile.is_some()
                        || output_interval
                    {
                        continue 'turn;
                    }
                    if let Some((_, next, _)) = completion {
                        end = end.min(*next);
                    }
                }
                offset += 1;
                if code.pc >= end
                    || offset == Self::MAX_SIMPLE_RUN
                    || session.engine.debugger_needs_turn()
                {
                    continue 'turn;
                }
            };
            if let Some(frame) = next_frame {
                self.push_frame(frame);
            }
        }
        self.finish_levels(session)?;
        if TRACKED {
            if let Some(state) = self.state.as_mut() {
                state.settled = None;
            }
        }
        pop(&mut self.values, 0).map(Break)
    }
}
