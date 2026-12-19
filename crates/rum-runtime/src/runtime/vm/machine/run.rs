//! Checked VM turns and bounded runs within the current borrowed Code frame.
use super::instructions::operand_fault;
#[cfg(test)]
use super::probe;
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

impl Machine {
    fn literal_stable(s: &mut Session, value: &Expr) -> bool {
        match value {
            Expr::Atom(Atom::Symbol(name)) => s.symbol_is_atom_evaluation_stable(name),
            Expr::Atom(_) => true,
            Expr::Call { .. } => guest::hostable_call_is_stable(s, value),
        }
    }
    pub(super) fn run(
        &mut self,
        session: &mut Session,
        active: usize,
        profile: &mut profile::Active,
    ) -> Result<Expr, EvalError> {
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
            #[cfg(test)]
            {
                probe::record(probe::Event::Turn);
                probe::observe_turn(self, session)?;
            }
            let output_interval = poll_guest(session)?;
            session.enforce_active_time_limit()?;
            if self.state.is_some() {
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
            } else if self.state.as_mut().and_then(|st| st.meter.take()).is_some() {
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
                        // A symbol's or inert datum's stability was adjudged
                        // when the frame was pushed; a host API (install an own
                        // value, set a context symbol) can reverse it while the
                        // machine is parked. Recheck as the compiled path does.
                        if !Self::literal_stable(session, &value) {
                            // Re-enter the normal path; the empty literal frame
                            // still yields its return boundary behind the result.
                            self.push_expression(session, value, false)?;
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
                        self.push_frame(Frame::Code(code));
                    } else {
                        self.pop_frame();
                    }
                    continue;
                }
                Frame::NativeReturn(slot) => {
                    slot.check_operand(self.values.len())?;
                    if slot.stops_child() {
                        return pop(&mut self.values, slot.base);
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
                    let step = f.advance(session, &mut self.values)?;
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
                        Step::Evaluate(expr) => self.push_expression(session, expr, false)?,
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
                    let step = f.advance(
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
                            if let Some(plan) = f.take_read() {
                                self.resume_prepared(session, expr, Some(plan), active, profile)?;
                            } else {
                                self.push_expression(session, expr, false)?;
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
                                self.prepared_application(session, app, value, profile)?;
                            } else if let Some(call) = original {
                                self.finish_prepared_call(session, &call, value)?;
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
                    let step = cursor.advance_turn(
                        session,
                        &mut self.values,
                        &self.program,
                        self.program.profile.as_ref().map(|_| profile.turn(depth)),
                    );
                    if sample {
                        session.set_vm_active_bytes(active);
                    }
                    let step = step?;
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
                        }
                        Step::Return(value) => {
                            if self.program.profile.is_some() {
                                profile.returned(depth, None);
                            }
                            let next = cursor.finish_exception(session, &value);
                            let application = cursor.application.take();
                            self.pop_frame();
                            self.active_evaluations.leave(self.frames.len());
                            if let Some(app) = application {
                                self.apply_callable(session, *app, value)?;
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
                    let step = cursor.advance(session, &mut self.values)?;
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
                        Step::Evaluate(expr) => self.push_expression(session, expr, false)?,
                        Step::Return(value) => {
                            self.pop_frame();
                            self.values.push(value);
                        }
                    }
                    continue;
                }
                Frame::Scope(scope) => {
                    // Leave the scope and its literal intact across an instruction pause.
                    if scope.pending.is_some() && session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    let hosted = scope.pending.is_some();
                    let mut own_value_symbol = None;
                    #[cfg(test)]
                    let mut noted = false;
                    let value = if let Some(expr) = scope.pending.take() {
                        let mut own_value = None;
                        if let Expr::Atom(Atom::Symbol(name)) = &expr {
                            if !name.is_system()
                                && matches!(&scope.phase, scope::Phase::Iterator(iter) if iter.hosts_symbol_body(*name))
                            {
                                own_value =
                                    guest::direct_own_value_atom(session, *name, &self.program);
                            }
                        }
                        let initial_stable =
                            own_value.is_none() && Self::literal_stable(session, &expr);
                        #[cfg(test)]
                        let stable = if initial_stable {
                            noted = session.vm_hosted_entry(scope)?;
                            if noted {
                                Self::check_waiting(parents, &self.program.blocks, session)?;
                                Self::literal_stable(session, &expr)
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
                                own_value = if let Expr::Atom(Atom::Symbol(name)) = &expr {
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
                        if let Some(value) = own_value {
                            if let Expr::Atom(Atom::Symbol(name)) = &expr {
                                own_value_symbol = Some(*name);
                            }
                            value
                        } else if !stable {
                            self.push_scope_code(session, expr)?;
                            #[cfg(test)]
                            if noted {
                                if let Some(Frame::Code(code)) = self.frames.last_mut() {
                                    code.entry_noted = true;
                                }
                            }
                            continue;
                        } else {
                            expr
                        }
                    } else {
                        pop(&mut self.values, scope.base)?
                    };
                    if self.values.len() != scope.base {
                        return Err(error("invalid scope return slot"));
                    }
                    #[cfg(test)]
                    if hosted
                        && matches!(&scope.phase, scope::Phase::Iterator(iter) if iter.awaiting_body())
                    {
                        self.program.body_deliveries += 1;
                    }
                    // Keep the hosted List, not its stability verdict. Each trip
                    // still gets a checked delivery under its own real binding.
                    if hosted && matches!(value, Expr::Call { .. }) {
                        if let scope::Phase::Iterator(iter) = &mut scope.phase {
                            if guest::unobserved(&self.program, session)
                                && iter.named_list_due(&value)
                                && Self::literal_rearm_admitted(&mut self.program, session)
                                && iter.rearm_known_named(session)
                            {
                                #[cfg(test)]
                                {
                                    self.program.interior_advances += 1;
                                }
                                scope.pending = Some(value);
                                continue;
                            }
                        }
                    }
                    // An interior `Do` trip that delivered the stored body
                    // atom advances in place: the scope keeps its box and
                    // frame slot and the delivered atom stays pending, so the
                    // next checked turn revalidates it as an ordinary
                    // delivery. A named trip additionally performs the real
                    // rebinding here. Bounds, the last trip, stale symbols,
                    // compiled bodies and errors keep the ordinary transitions
                    // below.
                    enum Interior {
                        None,
                        Counted,
                        Named,
                        CountedOwn(Symbol),
                        NamedOwn(Symbol),
                    }
                    let mut delivered = Some(value);
                    let interior = if hosted && matches!(delivered, Some(Expr::Atom(_))) {
                        match &scope.phase {
                            scope::Phase::Iterator(iter) => {
                                if let Some(symbol) = own_value_symbol {
                                    if iter.counted_symbol_trip_due(symbol) {
                                        Interior::CountedOwn(symbol)
                                    } else if iter.named_symbol_trip_due(symbol) {
                                        Interior::NamedOwn(symbol)
                                    } else {
                                        Interior::None
                                    }
                                } else {
                                    let Some(value) = delivered.as_ref() else {
                                        return Err(error("missing scope delivery"));
                                    };
                                    if iter.interior_trip_due(value) {
                                        Interior::Counted
                                    } else if iter.named_trip_due(value) {
                                        Interior::Named
                                    } else {
                                        Interior::None
                                    }
                                }
                            }
                            _ => Interior::None,
                        }
                    } else {
                        Interior::None
                    };
                    if !matches!(interior, Interior::None)
                        && Self::literal_rearm_admitted(&mut self.program, session)
                    {
                        let mut next_pending = None;
                        let advanced = if let scope::Phase::Iterator(iter) = &mut scope.phase {
                            match interior {
                                Interior::Counted => {
                                    iter.advance_interior();
                                    next_pending = delivered.take();
                                    true
                                }
                                Interior::Named => {
                                    let advanced = match delivered.as_ref() {
                                        Some(value) => iter.rearm_named(session, value),
                                        None => false,
                                    };
                                    if advanced {
                                        next_pending = delivered.take();
                                    }
                                    advanced
                                }
                                Interior::CountedOwn(symbol) => {
                                    iter.advance_interior();
                                    next_pending = Some(Expr::Atom(Atom::Symbol(symbol)));
                                    true
                                }
                                Interior::NamedOwn(symbol) => {
                                    let advanced = iter.rearm_symbol_named(session, symbol);
                                    if advanced {
                                        next_pending = Some(Expr::Atom(Atom::Symbol(symbol)));
                                    }
                                    advanced
                                }
                                Interior::None => false,
                            }
                        } else {
                            false
                        };
                        if advanced {
                            #[cfg(test)]
                            {
                                self.program.interior_advances += 1;
                            }
                            scope.pending = next_pending;
                            continue;
                        }
                    }
                    let Some(value) = delivered else {
                        return Err(error("missing scope delivery"));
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
                    let step = phase.resume(session, Ok(value), self)?;
                    self.scope_step(session, step)?;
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
                            self.finish_call(session, &source, value)?;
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
                let redirect = if let Some(plan) = &mut self.program.profile {
                    if code.pc == 0 {
                        if let Some(Frame::Scope(scope)) = parents.last() {
                            profile.scope_child(session, depth, &scope.phase);
                        }
                    }
                    profile.instruction(session, plan, code, block, depth)?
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
                let instruction = &block[code.pc];
                match instruction {
                    Instruction::Guest(op) => match op {
                        Op::Literal(held) => {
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
                                        self.finish_call(session, proof, result)?;
                                        continue 'turn;
                                    }
                                }
                                // With no locals, instantiate would only clone held.expr.
                                // Once compared, only tracing needs the actual source.
                                if code.locals.is_empty() && !self.program.tracing {
                                    let proof = CallComparison::compare(&held.expr, &result);
                                    self.finish_call(session, proof, result)?;
                                } else {
                                    let before = held.instantiate(&code.locals);
                                    self.finish_call(session, &before, result)?;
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
                                self.push_expression_compiled(session, call, false)?;
                                continue 'turn;
                            }
                            let result = match admitted_symbol(session, name)? {
                                Ok(_) => {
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
                            break code.feedback(
                                session,
                                *name,
                                *n,
                                *body,
                                values,
                                self.program.profile.as_ref().map(|_| profile.turn(depth)),
                            )?;
                        }
                        Op::Prepared(held) => {
                            code.issue_cold(session, offset)?;
                            let call = held.instantiate(&code.locals);
                            self.prepared_call(
                                session,
                                call,
                                self.program.profile.as_ref().map(|_| profile.turn(depth)),
                            )?;
                            continue 'turn;
                        }
                        Op::UserCall(name, n) => {
                            code.issue_cold(session, offset)?;
                            let args = guest::user_arguments(take(values, base, *n)?);
                            self.user_call(session, *name, args, profile)?;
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
                                values.truncate(start);
                                let args = args.clone();
                                self.publish_output_caller(session, *name);
                                let value = dispatch(session, *name, args)?;
                                self.values.push(value);
                                continue 'turn;
                            }
                            let args = take(values, base, *n)?;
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
                            self.apply_inline(session, function, args, profile)?;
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
                                self.push_call_stage(session, call)?;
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
                            break prepared;
                        }
                        Op::Input(n) => {
                            code.issue_cold(session, offset)?;
                            if !session.queued_input_responses.is_empty() {
                                poll_interrupt(session)?;
                            }
                            let args = guest::user_arguments(take(values, base, *n)?);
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
                                self.push_call_stage(session, expr)?;
                            }
                            continue 'turn;
                        }
                        Op::Build(name, attrs, slots) => {
                            use crate::runtime::CallArgumentMode;
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, slots.len())?;
                            if matches!(slots.as_slice(), [(CallArgumentMode::Hold, true)])
                                && self.can_finish_held_atom(session, *name, *attrs, &args)
                            {
                                self.complete_build(session, *name, args.into(), None)?;
                            } else {
                                let (args, restore) =
                                    session.build_arguments(*name, *attrs, args, slots)?;
                                self.build(session, *name, *attrs, args, restore, profile)?;
                            }
                            continue 'turn;
                        }
                        Op::DispatchPrepared(name, splice, ordinary) => {
                            code.issue_cold(session, offset)?;
                            let args = take(values, base, splice.len())?;
                            let args =
                                guest::dispatch_arguments(session, *name, args, splice, *ordinary);
                            self.dispatch_prepared(session, *name, args, active, profile)?;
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
                            self.push_expression(session, local, false)?;
                        }
                        continue 'turn;
                    }
                    Instruction::Discard => {
                        code.issue();
                        if values.len() <= base {
                            return Err(operand_fault(session, offset, "missing operand"));
                        }
                        values.pop();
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
                            values.truncate(start);
                            values.push(answer);
                            code.pc = *end;
                        }
                    }
                    Instruction::List(name, n, splice) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *n)?;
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
                            self.scan_definitions(session, head, args)?;
                        } else {
                            values.push(Expr::call_with_shared_args(head, args));
                        }
                        continue 'turn;
                    }
                    Instruction::Plus(name, n) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *n)?;
                        self.eager_primitive(session, *name, args, profile)?;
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
                        self.call_unary(session, name, arg, profile)?;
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
                        break code.each(session, *mode, *body, path, values, admitted)?;
                    }
                    Instruction::InputString(n) => {
                        code.issue_cold(session, offset)?;
                        if session.queued_input_responses.is_empty() {
                            poll_guest(session)?;
                        } else {
                            poll_interrupt(session)?;
                        }
                        let args = guest::user_arguments(take(values, base, *n)?);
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
                        }
                        continue 'turn;
                    }
                    Instruction::EvaluateHeld(held, top) => {
                        code.issue_cold(session, offset)?;
                        let expr = held.instantiate(&code.locals);
                        let top = *top;
                        self.push_expression(session, expr, top)?;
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
                        } else {
                            values.push(value);
                        }
                        continue 'turn;
                    }
                    Instruction::LogicResult(logic, count) => {
                        code.issue_cold(session, offset)?;
                        let operands = take(values, base, *count)?;
                        values.push(logic.finish(operands));
                        continue 'turn;
                    }
                    Instruction::Total(count) => {
                        code.issue_cold(session, offset)?;
                        let args = take(values, base, *count)?;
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
        pop(&mut self.values, 0)
    }
}
