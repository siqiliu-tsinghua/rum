//! The host input boundary owns one machine. Normal returns, calls and
//! traversal callbacks run in a loop over the machine's two stacks.
use std::sync::Mutex;

use super::boundary::{Boundary, BoundaryFrame};
use super::bytecode::{Instruction, Program, Traversal};
use super::dispatch::{admitted, admitted_symbol, dispatch, require_stable_symbol};
use super::error;
use super::feedback::Step;
use super::frames::{Code, Each, Frame};
use super::resources::{ParkedMachine, poll_interrupt};
use super::trace::{TraversalTrace, at_path, pass};
use crate::runtime::arithmetic::parts::total_tail;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{
    EvalError, Session, expr_as_symbol, is_system_symbol_name, system_expr, truthiness_symbol,
};
use rum_core::{Atom, Expr, Symbol};

pub(in crate::runtime) fn evaluate(session: &mut Session, expr: Expr) -> Result<Expr, EvalError> {
    poll_interrupt(session)?;
    let _execution = crate::runtime::profiling::logical::ExecutionScope::enter(session);
    let machine = Machine::new(session, expr)?;
    // Resuming a native return slot can itself read another guest option.
    let native_resume = session.resuming_suspension.is_some();
    machine.drive_segment(session, None, native_resume)
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Machine {
    pub(in crate::runtime) program: Program,
    pub(in crate::runtime) frames: Vec<Frame>,
    pub(in crate::runtime) values: Vec<Expr>,
    /// Active symbol evaluations retain their entry epoch through host pauses.
    pub(super) active_evaluations: super::cycles::Active,
    /// Immediate own values verified symbol-free, with the generation and the
    /// attribute revision that made the verdict valid.
    pub(super) closed_own_values: Vec<(Symbol, u64, u64)>,
    pub(super) parked_profile: Option<Box<super::profile::Parked>>,
}

impl Machine {
    pub(in crate::runtime) fn new(session: &Session, expr: Expr) -> Result<Self, EvalError> {
        let program = Program::compile(session, &expr)?;
        let root = Code::new(
            program.entry,
            0,
            Vec::new(),
            program.tracing.then_some(expr),
        );
        Ok(Self {
            program,
            frames: vec![Frame::Code(root)],
            values: Vec::new(),
            active_evaluations: Default::default(),
            closed_own_values: Vec::new(),
            parked_profile: None,
        })
    }

    pub(super) fn drive(self, session: &mut Session) -> Result<Expr, EvalError> {
        self.drive_after_wake(session, None)
    }

    pub(super) fn drive_after_wake(
        self,
        session: &mut Session,
        wake_error: Option<EvalError>,
    ) -> Result<Expr, EvalError> {
        self.drive_segment(session, wake_error, false)
    }

    fn drive_segment(
        mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
        native_resume: bool,
    ) -> Result<Expr, EvalError> {
        let parent = session.engine.enter_segment(native_resume);
        let active = session.engine.active_bytes();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_after_wake(session, wake_error)
        }));
        session.engine.leave_segment(parent);
        let outcome = match outcome {
            Ok(result) => result,
            Err(payload) => {
                self.restore_panicked_trials(session);
                session.set_vm_active_bytes(active);
                std::panic::resume_unwind(payload)
            }
        };
        if matches!(outcome, Err(crate::suspended_request_error!(EvalError))) {
            let input = matches!(outcome, Err(EvalError::InputRequired { .. }));
            session.engine.parked(input);
            if !input {
                session.begin_vm_pause();
            }
            let guards = self
                .frames
                .iter()
                .rev()
                .filter_map(|frame| match frame {
                    Frame::Scope(f) => f.phase.retirement(),
                    _ => None,
                })
                .collect::<Vec<_>>();
            // A nested cleanup can itself wait for input. The retirement driver
            // compares the leaf depth with its caller before requeueing it.
            for frame in self.frames.iter().rev() {
                if let Frame::Scope(scope) = frame {
                    #[cfg(any(test, feature = "test-continuation-slots"))]
                    if input {
                        if let super::scope::Phase::Monitor(m) = &scope.phase {
                            m.count_parked_option();
                        }
                    }
                    if let super::scope::Phase::File(cursor) = &scope.phase {
                        cursor.leave_segment(session);
                    }
                }
            }
            let caller = session.evaluation_depth;
            let leaf_depth = caller.get().saturating_add(self.frames.len());
            let boundary = Boundary::Machine {
                machine: Mutex::new(Some(ParkedMachine(self))),
                input,
                caller_depth: caller.get(),
            };
            let scopes = guards
                .into_iter()
                .map(|guard| (caller.get(), Boundary::Scope(guard)));
            for (depth, payload) in std::iter::once((leaf_depth, boundary)).chain(scopes) {
                session.evaluation_depth.restore(depth);
                crate::resume_or_suspend!(insert session, BoundaryFrame { payload });
            }
            session.evaluation_depth = caller;
            return outcome;
        }
        if parent == super::pause::Segment::Idle && !native_resume {
            session.engine.resume_step(false);
        }
        outcome
    }

    #[cfg(test)]
    pub(in crate::runtime) fn run_until_input(
        &mut self,
        session: &mut Session,
    ) -> Result<Expr, EvalError> {
        self.run_after_wake(session, None)
    }

    fn run_after_wake(
        &mut self,
        session: &mut Session,
        wake_error: Option<EvalError>,
    ) -> Result<Expr, EvalError> {
        let mut profile = super::profile::Active::resume(self.parked_profile.take());
        if let Some(error) = wake_error {
            self.raise(session, error, &mut profile)?;
        }
        let result = self.run_segment(session, &mut profile);
        if matches!(result, Err(crate::suspended_request_error!(EvalError))) {
            self.parked_profile =
                profile.park(matches!(result, Err(EvalError::InputRequired { .. })));
        }
        result
    }

    fn run_segment(
        &mut self,
        session: &mut Session,
        profile: &mut super::profile::Active,
    ) -> Result<Expr, EvalError> {
        let active = session.engine.active_bytes();
        let mut result = self.run(session, active, profile);
        while let Err(err) = result {
            if let EvalError::InputRequired { request } = &err {
                match self.retire_child(session, request, profile) {
                    Ok(true) => {
                        result = self.run(session, active, profile);
                        continue;
                    }
                    Err(e) => {
                        result = Err(e);
                        continue;
                    }
                    Ok(false) => (),
                }
            }
            if matches!(err, crate::suspended_request_error!(EvalError)) {
                result = Err(err);
                break;
            }
            match self.raise(session, err, profile) {
                Ok(()) => result = self.run(session, active, profile),
                Err(err) => {
                    result = Err(err);
                    break;
                }
            }
        }
        session.set_vm_active_bytes(active);
        result
    }

    fn run(
        &mut self,
        session: &mut Session,
        active: usize,
        profile: &mut super::profile::Active,
    ) -> Result<Expr, EvalError> {
        if session.has_up_value_definitions && !super::guest::supported_upvalues(session) {
            return Err(error("unsupported session upvalues"));
        }
        while !self.frames.is_empty() {
            poll_interrupt(session)?;
            session.enforce_active_time_limit()?;
            self.check_stack(session)?;
            if session.current_memory_limit.is_some() {
                self.charge_active(session, active)?;
            }
            if self.program.tracing && self.dispatch_monitor_event(session)? {
                continue;
            }
            let depth = self.frames.len();
            let frame = self
                .frames
                .last_mut()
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
                        let stale = match &value {
                            Expr::Atom(Atom::Symbol(name)) => {
                                !session.symbol_is_atom_evaluation_stable(name)
                            }
                            Expr::Atom(_) => false,
                            Expr::Call { .. } => !session.cached_expr_is_evaluation_stable(&value),
                        };
                        if stale {
                            // Re-enter the normal path; the empty literal frame
                            // still yields its return boundary behind the result.
                            self.push_expression(session, value, false)?;
                            continue;
                        }
                        self.values.push(value);
                    } else {
                        self.frames.pop();
                    }
                    continue;
                }
                Frame::Each(each) => {
                    if let Some(code) =
                        each.advance(session, &mut self.values, &mut self.program)?
                    {
                        self.frames.push(Frame::Code(code));
                    } else {
                        self.frames.pop();
                    }
                    continue;
                }
                Frame::Feedback(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    match f.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            self.push_expression(session, expr, false)?;
                        }
                        Step::Return(value) => {
                            self.frames.pop();
                            self.values.push(value);
                        }
                    }
                    continue;
                }
                Frame::Prepared(f) => {
                    if session.engine.pause_before_instruction() {
                        return Err(EvalError::VmPaused);
                    }
                    match f.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => self.push_expression(session, expr, false)?,
                        Step::Return(value) => {
                            let apply = f.apply;
                            let original = f.original.take();
                            self.frames.pop();
                            if apply {
                                let Expr::Call { head, args } = value else {
                                    return Err(error("invalid prepared application"));
                                };
                                let Some(&name) = expr_as_symbol(&head) else {
                                    return Err(error("invalid prepared user head"));
                                };
                                self.general_call(session, name, args)?;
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
                    match cursor.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => {
                            if let Some(scope) = cursor.option_scope.take() {
                                session.option_value_scopes.push(scope);
                                session.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::OptionValueScopes);
                                self.scope_step(
                                    session,
                                    super::scope::Next::Eval(expr, super::scope::Phase::PopOptions),
                                )?;
                            } else {
                                self.push_expression(session, expr, false)?;
                            }
                        }
                        Step::Return(value) => {
                            let next = cursor.finish_exception(session, &value);
                            self.frames.pop();
                            self.active_evaluations.leave(self.frames.len());
                            if let Some(next) = next {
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
                    match cursor.advance(session, &mut self.values)? {
                        Step::Continue => (),
                        Step::Evaluate(expr) => self.push_expression(session, expr, false)?,
                        Step::Return(value) => {
                            self.frames.pop();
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
                    let value = if let Some(expr) = scope.pending.take() {
                        let stable = match &expr {
                            Expr::Atom(Atom::Symbol(name)) => {
                                session.symbol_is_atom_evaluation_stable(name)
                            }
                            Expr::Atom(_) => true,
                            Expr::Call { .. } => session.cached_expr_is_evaluation_stable(&expr),
                        };
                        if !stable {
                            self.push_scope_code(session, expr)?;
                            continue;
                        }
                        expr
                    } else {
                        pop(&mut self.values, scope.base)?
                    };
                    if self.values.len() != scope.base {
                        return Err(error("invalid scope return slot"));
                    }
                    let Some(Frame::Scope(mut scope)) = self.frames.pop() else {
                        return Err(error("missing scope frame"));
                    };
                    // Only a body delivery reuses the verdict above: the bounds
                    // delivery validates the count expression, not the body.
                    let body_delivery = matches!(
                        &scope.phase,
                        super::scope::Phase::Iterator(iter) if iter.awaiting_body()
                    );
                    let phase = std::mem::replace(&mut scope.phase, super::scope::Phase::Tail);
                    let step = phase.resume(session, Ok(value), &mut self.program)?;
                    // An interior counted-Do trip whose body is the same hosted
                    // atom re-arms this scope in place, keeping its box and
                    // frame slot: the delivery check above just validated the
                    // atom, stale by nothing, so only the host conditions that
                    // can change while parked are re-evaluated. The next
                    // delivery still pauses and rechecks live stability.
                    let step = if hosted && body_delivery {
                        match step {
                            super::scope::Next::IteratorBody(expr, iter)
                                if iter.rearmable_literal(&expr)
                                    && self.literal_rearm_hostable(session) =>
                            {
                                #[cfg(test)]
                                {
                                    self.program.rearmed_literals += 1;
                                }
                                scope.phase = super::scope::Phase::Iterator(iter);
                                scope.pending = Some(expr);
                                self.frames.push(Frame::Scope(scope));
                                continue;
                            }
                            other => other,
                        }
                    } else {
                        step
                    };
                    self.scope_step(session, step)?;
                    continue;
                }
                Frame::Code(code) => code,
            };
            let block = &self.program.blocks[code.block];
            if let Some((start, end, source)) = block.completions.get(code.next_completion) {
                if *end <= code.pc {
                    code.next_completion += 1;
                    if *end == code.pc && *start <= code.last_pc && code.last_pc < *end {
                        let result = self
                            .values
                            .last()
                            .ok_or_else(|| error("missing completed expression"))?;
                        let stable = super::guest::stable_data(session, result)
                            || session.cached_expr_is_evaluation_stable(result);
                        if self.program.tracing || !stable {
                            let source = source.instantiate(&code.locals);
                            let value = pop(&mut self.values, code.base)?;
                            self.finish_call(session, &source, value)?;
                        }
                    }
                    continue;
                }
            }
            let Some(instruction) = block.get(code.pc) else {
                if self.values.len().checked_sub(code.base) != Some(1) {
                    return Err(error("code block must return exactly one value"));
                }
                if self.program.profile.is_some() {
                    profile.returned(depth, None);
                }
                self.program.release_block(code.block);
                self.frames.pop();
                self.active_evaluations.leave(self.frames.len());
                continue;
            };
            if session.engine.pause_before_instruction() {
                return Err(EvalError::VmPaused);
            }
            if let Some(plan) = &mut self.program.profile {
                profile.instruction(session, plan, code.block, block.len(), code.pc, depth);
            }
            #[cfg(test)]
            if code.pc == 0 {
                if let Some((watched, _, entries)) = &mut self.program.observed_body {
                    *entries += usize::from(block.root.as_ref() == Some(watched));
                }
            }
            code.last_pc = code.pc;
            code.pc += 1;
            match instruction {
                Instruction::Guest(super::guest::Op::FinishCall(_))
                    if !self.program.tracing
                        && self.values.len() > code.base
                        && matches!(
                            self.values.last(),
                            Some(Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                        ) => {}
                Instruction::Guest(op) => {
                    let op = op.clone();
                    self.execute_guest(session, op)?;
                }
                Instruction::Push(value) => {
                    if let Some(name) = expr_as_symbol(value) {
                        if session.symbol_is_atom_evaluation_stable(name) {
                            self.values.push(value.clone());
                            continue;
                        }
                        if session.vm_loads_stub(name) {
                            self.scope_step(session, Session::vm_autoload(*name))?;
                            continue;
                        }
                        if let Some(result) = session.vm_context_symbol(*name) {
                            let result = result?;
                            super::trace::pass(session, value, &result);
                            self.values.push(result);
                            continue;
                        }
                        if let Some(body) = super::guest::own_value(session, *name)? {
                            if let Some(guard) = super::guest::own_guard(session, *name, &body) {
                                self.scope_step(session, guard)?;
                                continue;
                            }
                            if &body != value {
                                self.push_own_value(session, *name, body)?;
                                continue;
                            }
                        } else {
                            require_stable_symbol(session, name)?;
                        }
                    }
                    self.values.push(value.clone());
                }
                Instruction::Local(slot) => {
                    let value = code
                        .locals
                        .get(*slot)
                        .ok_or_else(|| error("unbound lexical slot"))?;
                    self.values.push(value.clone());
                }
                Instruction::Discard => {
                    pop(&mut self.values, code.base)?;
                }
                Instruction::List(name, n, splice) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    let args = if *splice {
                        super::guest::list_arguments(args)
                    } else {
                        args
                    };
                    if session
                        .definitions
                        .get(name)
                        .is_some_and(|d| !d.down_values.is_empty())
                    {
                        self.scan_definitions(
                            session,
                            Expr::Atom(Atom::Symbol(*name)),
                            args.into(),
                        )?;
                    } else {
                        self.values
                            .push(Expr::call(Expr::Atom(Atom::Symbol(*name)), args));
                    }
                }
                Instruction::Plus(name, n) => {
                    let args = take(&mut self.values, code.base, *n)?;
                    if session.has_up_value_definitions {
                        if let Some(rhs) = super::guest::arithmetic_rule(session, "Plus", &args)? {
                            self.push_rule_rhs(session, rhs)?;
                            continue;
                        }
                        // Plus[x] is also the single-term reduction of a contraction.
                        if let [term] = args.as_slice() {
                            if let Err(denied) = admitted_symbol(session, *name)? {
                                self.values.push(denied);
                            } else {
                                self.values.push(term.clone());
                            }
                            continue;
                        }
                    }
                    if !args.iter().all(super::guest::algebraic_term) {
                        if args.iter().any(|a| matches!(a, Expr::Call { head, .. } if is_system_symbol_name(head, "List"))) {
                            let name = *name;
                            self.thread_arithmetic(session, name, args)?;
                            continue;
                        }
                        return Err(error("Plus requires integer operands or symbolic terms"));
                    }
                    self.values.push(dispatch(session, *name, args.into())?);
                }
                Instruction::Define(id) => {
                    let def = &self.program.definitions[*id];
                    let op = Symbol::system("SetDelayed");
                    let stable_head = matches!(&def.lhs, Expr::Call { head, .. }
                        if expr_as_symbol(head).is_some_and(|name| session.symbol_is_atom_evaluation_stable(name)
                            && session.attribute_set_for_symbol(name).is_empty()));
                    if stable_head {
                        let value = match admitted_symbol(session, op)? {
                            Ok(_) => session.vm_commit_definition(
                                op,
                                Default::default(),
                                None,
                                def.lhs.clone(),
                                Some(def.rhs.clone()),
                            )?,
                            Err(denied) => denied,
                        };
                        self.values.push(value);
                    } else {
                        let args = vec![def.lhs.clone(), def.rhs.clone()].into();
                        self.frames.push(Frame::Prepared(Box::new(
                            super::prepared::Prepared::new(session, op, args, self.values.len()),
                        )));
                    }
                }
                Instruction::Call(name) => {
                    let name = *name;
                    let arg = pop(&mut self.values, code.base)?;
                    self.call_unary(session, name, arg)?;
                }
                Instruction::Each(mode, body, path) => {
                    let name = match mode {
                        Traversal::Map => "Map",
                        Traversal::Scan => "Scan",
                        Traversal::Fold => "Fold",
                    };
                    let list = pop(&mut self.values, code.base)?;
                    if let Err(denied) = admitted(session, name)? {
                        if *mode == Traversal::Fold {
                            pop(&mut self.values, code.base)?;
                        }
                        if let Some(source) = &code.trace_source {
                            pass(session, at_path(source, path)?, &denied);
                        }
                        self.values.push(denied);
                        continue;
                    }
                    let Expr::Call { head, args } = list else {
                        return Err(error("traversal requires a List"));
                    };
                    if !is_system_symbol_name(&head, "List") {
                        return Err(error("traversal requires a List"));
                    }
                    let trace = match &code.trace_source {
                        Some(source) => Some(TraversalTrace::start(
                            session,
                            *mode,
                            at_path(source, path)?,
                            &args,
                        )?),
                        None => None,
                    };
                    let base = self
                        .values
                        .len()
                        .checked_sub(usize::from(*mode == Traversal::Fold))
                        .ok_or_else(|| error("missing Fold seed"))?;
                    let each = Each::new(*mode, *body, args, base, code.locals.clone(), trace);
                    self.frames.push(Frame::Each(each));
                }
                Instruction::InputString(n) => {
                    poll_interrupt(session)?;
                    let args = take(&mut self.values, code.base, *n)?;
                    self.values.push(dispatch(
                        session,
                        Symbol::system("InputString"),
                        args.into(),
                    )?);
                }
                Instruction::Guard(name, end) => {
                    if let Err(denied) = admitted_symbol(session, *name)? {
                        if name.is_system_name("If") {
                            pop(&mut self.values, code.base)?;
                        }
                        self.values.push(denied);
                        code.pc = *end;
                    }
                }
                Instruction::Jump(dest) => code.pc = *dest,
                Instruction::Branch(branch) => {
                    let condition = pop(&mut self.values, code.base)?;
                    match truthiness_symbol(&condition) {
                        Some(true) => (),
                        Some(false) => code.pc = branch.when_false,
                        None => {
                            self.values.push(condition);
                            code.pc = branch.when_unknown;
                        }
                    }
                }
                Instruction::Residual(held, index, end) => {
                    code.pc = *end;
                    let condition = pop(&mut self.values, code.base)?;
                    let source = held.instantiate(&code.locals);
                    let Expr::Call { head, args } = &source else {
                        return Err(error("invalid held conditional"));
                    };
                    if args[*index] == condition {
                        self.values.push(source);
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
                }
                Instruction::EvaluateHeld(held, top) => {
                    let expr = held.instantiate(&code.locals);
                    let top = *top;
                    self.push_expression(session, expr, top)?;
                }
                Instruction::InvalidConditional(name, held) => {
                    let source = held.instantiate(&code.locals);
                    let Expr::Call { args, .. } = &source else {
                        return Err(error("invalid conditional diagnostic source"));
                    };
                    let mut args = args.to_vec();
                    if name.is_system_name("If") && !args.is_empty() {
                        args[0] = pop(&mut self.values, code.base)?;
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
                        self.values.push(value);
                    }
                }
                Instruction::LogicOperand(logic, index, end) => {
                    let value = self
                        .values
                        .last()
                        .ok_or_else(|| error("missing logical operand"))?;
                    if let Some(answer) = logic.short_circuit(value) {
                        take(&mut self.values, code.base, index + 1)?;
                        self.values.push(answer);
                        code.pc = *end;
                    }
                }
                Instruction::LogicResult(logic, count) => {
                    let operands = take(&mut self.values, code.base, *count)?;
                    self.values.push(logic.finish(operands));
                }
                Instruction::Total(count) => {
                    let args = take(&mut self.values, code.base, *count)?;
                    if let Err(denied) = admitted(session, "Total")? {
                        self.values.push(denied);
                    } else if let Some(tail) = total_tail(&args) {
                        self.push_expression(session, tail, true)?;
                    } else {
                        self.values.push(Expr::call(system_expr("Total"), args));
                    }
                }
                Instruction::Reject(message) => return Err(EvalError::VmError(message.clone())),
                Instruction::TracePass(path) => {
                    let source = code
                        .trace_source
                        .as_ref()
                        .ok_or_else(|| error("missing trace source"))?;
                    let value = self
                        .values
                        .last()
                        .ok_or_else(|| error("missing trace result"))?;
                    pass(session, at_path(source, path)?, value);
                }
            }
        }
        pop(&mut self.values, 0)
    }

    /// Re-evaluate the conditions an in-place literal re-arm inherits from
    /// `enter_scope`. The stability verdict is the delivery check just made
    /// for the same atom; tracing, profiling and the memory limit can change
    /// while the machine is parked.
    fn literal_rearm_hostable(&mut self, s: &Session) -> bool {
        self.program.tracing = s.vm_trace_passes();
        !self.program.tracing && self.program.profile.is_none() && s.current_memory_limit.is_none()
    }
}

pub(super) fn pop(values: &mut Vec<Expr>, base: usize) -> Result<Expr, EvalError> {
    if values.len() <= base {
        return Err(error("missing operand"));
    }
    values.pop().ok_or_else(|| error("missing operand"))
}

pub(super) fn take(
    values: &mut Vec<Expr>,
    base: usize,
    count: usize,
) -> Result<Vec<Expr>, EvalError> {
    let start = values
        .len()
        .checked_sub(count)
        .filter(|start| *start >= base)
        .ok_or_else(|| error("missing operands"))?;
    Ok(values.split_off(start))
}
