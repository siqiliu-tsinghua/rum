use super::*;

impl Compiler<'_, '_> {
    pub(super) fn guard(&mut self, name: Symbol) -> usize {
        let pc = self.code.len();
        self.code.push(Instruction::Guard(name, pc));
        pc
    }

    pub(super) fn finish_guard(&mut self, pc: usize, name: Symbol, arity: usize) {
        self.record_range(pc, super::super::profile::Site::Guard(arity));
        self.code[pc] = Instruction::Guard(name, self.code.len());
    }

    // An unselected branch can contain any guest syntax. A selected unsupported
    // branch faults at its instruction, after the effects leading up to it.
    pub(super) fn held_child(
        &mut self,
        expr: &Expr,
        index: usize,
        top: bool,
    ) -> Result<(), EvalError> {
        let start = self.code.len();
        let ranges = self.profile_ranges.len();
        let completions = self.code.completions.len();
        let sources = self.code.sources.len();
        let builds = self.code.guards.builds.len();
        let checkpoint = self.program.watermark();
        let fallback = match self.child(expr, index, top) {
            Err(EvalError::VmError(message)) => Instruction::Reject(message),
            Err(EvalError::StackLimitExceeded { .. }) => {
                // Retry a selected operand after the enclosing compiler frames return.
                Instruction::EvaluateHeld(Held::new(expr, self.locals), top)
            }
            result => return result,
        };
        self.reads.fresh_only();
        self.program.truncate_to(checkpoint);
        self.code.truncate(start);
        self.code.completions.truncate(completions);
        self.code.sources.truncate(sources);
        self.code.guards.builds.truncate(builds);
        self.profile_ranges.truncate(ranges);
        self.code.push(fallback);
        Ok(())
    }

    /// A raw block still owns Sequence splicing. The prepared path already
    /// spliced each argument once, including results of Evaluate escapes.
    pub(super) fn compound_items(
        &mut self,
        args: &[Expr],
        top: bool,
        raw: Option<Symbol>,
    ) -> Result<(), EvalError> {
        let mut emitted = false;
        for (i, arg) in args.iter().enumerate() {
            if let Some(items) = canonical_call_args(arg, "Sequence")
                .filter(|_| raw.is_some_and(|name| !self.attributes(name).sequence_hold()))
            {
                self.path.push(i);
                for (j, item) in items.iter().enumerate() {
                    if emitted {
                        self.code.push(Instruction::Discard);
                    }
                    let item_start = self.code.len();
                    self.held_child(item, j, top)?;
                    self.record_range(item_start, super::super::profile::Site::Item);
                    emitted = true;
                }
                self.path.pop();
            } else {
                if emitted {
                    self.code.push(Instruction::Discard);
                }
                let item_start = self.code.len();
                self.held_child(arg, i, top)?;
                self.record_range(item_start, super::super::profile::Site::Item);
                emitted = true;
            }
        }
        if !emitted {
            self.code.push(Instruction::Push(system_expr("Null")));
        }
        Ok(())
    }

    fn jump(&mut self) -> usize {
        let pc = self.code.len();
        self.code.push(Instruction::Jump(pc));
        pc
    }

    pub(super) fn emit_if(
        &mut self,
        expr: &Expr,
        name: Symbol,
        args: &[Expr],
        top: bool,
    ) -> Result<(), EvalError> {
        self.child(&args[0], 0, false)?; // If has HoldRest
        let guard = self.guard(name);
        self.if_branches(expr, args, top)?;
        self.finish_guard(guard, name, args.len());
        Ok(())
    }

    fn if_branches(&mut self, expr: &Expr, args: &[Expr], top: bool) -> Result<(), EvalError> {
        let branch = self.jump();
        self.held_child(&args[1], 1, top)?;
        let yes = self.jump();
        let when_false = self.code.len();
        if let Some(arg) = args.get(2) {
            self.held_child(arg, 2, top)?;
        } else {
            self.code.push(Instruction::Push(system_expr("Null")));
        }
        let no = self.jump();
        let when_unknown = self.code.len();
        if let Some(arg) = args.get(3) {
            self.code.push(Instruction::Discard);
            self.held_child(arg, 3, top)?;
        } else {
            let end = self.code.len() + 1;
            self.code
                .push(Instruction::Residual(Held::new(expr, self.locals), 0, end));
        }
        self.code[branch] = Instruction::Branch(Branch {
            when_false,
            when_unknown,
        });
        self.code[yes] = Instruction::Jump(self.code.len());
        self.code[no] = Instruction::Jump(self.code.len());
        Ok(())
    }

    pub(super) fn emit_which(
        &mut self,
        expr: &Expr,
        name: Symbol,
        args: &[Expr],
        top: bool,
    ) -> Result<(), EvalError> {
        let guard = self.guard(name);
        let mut returns = Vec::new();
        for (i, pair) in args.chunks_exact(2).enumerate() {
            let index = 2 * i;
            self.held_child(&pair[0], index, false)?;
            let branch = self.jump();
            self.held_child(&pair[1], index + 1, top)?;
            returns.push(self.jump());
            let when_unknown = self.jump();
            let when_false = self.code.len();
            self.code[branch] = Instruction::Branch(Branch {
                when_false,
                when_unknown,
            });
            // A symbolic condition retains the original pairs, including the
            // earlier tests. A changed residual gets the walker's next pass.
            self.code[when_unknown] = Instruction::Residual(Held::new(expr, self.locals), index, 0);
            returns.push(when_unknown);
        }
        self.code.push(Instruction::Push(system_expr("Null")));
        let end = self.code.len();
        for pc in returns {
            match &mut self.code[pc] {
                Instruction::Residual(_, _, dest) => *dest = end,
                instr => *instr = Instruction::Jump(end),
            }
        }
        self.finish_guard(guard, name, args.len());
        Ok(())
    }

    pub(super) fn emit_logic(&mut self, name: Symbol, args: &[Expr]) -> Result<(), EvalError> {
        let logic = Logic::new(name);
        let guard = self.guard(name);
        let mut checks = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            self.held_child(arg, i, false)?;
            checks.push(self.jump());
        }
        self.code.push(Instruction::LogicResult(logic, args.len()));
        for (index, pc) in checks.into_iter().enumerate() {
            self.code[pc] = Instruction::LogicOperand(logic, index, self.code.len());
        }
        self.finish_guard(guard, name, args.len());
        Ok(())
    }
}

impl Program {
    /// The caller has prepared every operand and checked the installed
    /// instruction. Emit only the selected control operation, not a second
    /// round of hold escapes.
    pub(in crate::runtime::vm) fn prepared_control(
        &mut self,
        s: &Session,
        name: Symbol,
        args: rum_core::SharedArgs,
        base: usize,
    ) -> Result<super::super::frames::Code, EvalError> {
        let expr = Expr::call_with_shared_args(Expr::Atom(Atom::Symbol(name)), args.clone());
        let block = self.blocks.len();
        let defs = self.definitions.len();
        let mut compiler = Compiler {
            program: self,
            reads: &mut Reads::plain(s),
            locals: &[],
            code: Block {
                guards: guards::Guards::new(s),
                ..Default::default()
            },
            path: Vec::new(),
            profile_ranges: Vec::new(),
            nesting: 0,
            has_inline_arguments: false,
            evaluated_locals: false,
        };
        match (name.name(), args.as_ref()) {
            ("If", [condition, _, ..]) => {
                compiler.child(condition, 0, false)?;
                compiler.if_branches(&expr, &args, false)?;
            }
            ("CompoundExpression", _) => compiler.compound_items(&args, false, None)?,
            _ => return Err(error("invalid prepared control operation")),
        }
        let ranges = compiler.profile_ranges;
        let mut code = compiler.code;
        if compiler.has_inline_arguments {
            let inline = code.index_arguments();
            self.max_inline_depth = self.max_inline_depth.max(inline);
            code.depth_width = code.depth_width.max(inline);
        }
        let id = self.blocks.len();
        self.blocks.push(code);
        if let Some(plan) = &mut self.profile {
            plan.install(id, ranges);
        }
        self.temporaries.push((id, block, defs));
        Ok(super::super::frames::Code::new(
            id,
            base,
            Vec::new(),
            self.tracing.then_some(expr),
        ))
    }
}
