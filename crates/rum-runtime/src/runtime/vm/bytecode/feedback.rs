use super::*;
use crate::runtime::vm::{feedback::FAMILY, guest::Op};
use crate::runtime::{CallArgumentMode, parse_function, plan_call_argument_preparation};

impl Compiler<'_> {
    pub(super) fn emit_list(&mut self, name: Symbol, args: &[Expr]) -> Result<(), EvalError> {
        // An integer or string gives the same operand under every hold mode.
        let attrs = (!scalar_literals(args)).then(|| self.session.attribute_set_for_symbol(&name));
        if let Some(held) =
            attrs.filter(|a| a.hold_attribute() != crate::runtime::HoldAttribute::None)
        {
            for (i, arg) in args.iter().enumerate() {
                let plan = plan_call_argument_preparation(held, i, arg.clone());
                if matches!(plan.mode, CallArgumentMode::Evaluate) {
                    self.held_child(&plan.expr, i, false)?;
                } else {
                    // An inert List retains an unspliced Unevaluated wrapper.
                    self.code
                        .push(Instruction::Guest(Op::Literal(Held::new(arg, self.locals))));
                }
            }
        } else {
            for (i, arg) in args.iter().enumerate() {
                self.child(arg, i, false)?;
            }
        }
        self.code.push(Instruction::List(
            name,
            args.len(),
            attrs.is_some_and(|a| !a.sequence_hold()),
        ));
        Ok(())
    }

    pub(super) fn extended(
        &mut self,
        name: Symbol,
        expr: &Expr,
        args: &[Expr],
        _top: bool,
    ) -> Result<bool, EvalError> {
        let n = name.name();
        if FAMILY.contains(&n) && self.session.engine.feedback.is_some() {
            let body = if let ("Fold", [function, _, _], false) = (n, args, self.program.tracing) {
                let blocks = self.program.blocks.len();
                let definitions = self.program.definitions.len();
                match self.callback_block(function, 2) {
                    Ok(body) => Some(body),
                    Err(_) => {
                        self.program.blocks.truncate(blocks);
                        if let Some(plan) = &mut self.program.profile {
                            plan.truncate(blocks);
                        }
                        self.program.definitions.truncate(definitions);
                        None
                    }
                }
            } else {
                None
            };
            if let (Some(block), [_, seed, source]) = (body, args) {
                if matches!(seed, Expr::Atom(Atom::Integer(_) | Atom::String(_)))
                    && literal_list(source)
                {
                    // Function is the only argument with a dispatch obligation.
                    // The instruction checks it before Fold and retains the literal List.
                    self.code.push(Instruction::Guest(Op::LiteralFold(
                        Held::new(expr, self.locals),
                        block,
                    )));
                    return Ok(true);
                }
            }
            let attrs = self.session.attribute_set_for_symbol(&name);
            for (i, arg) in args.iter().enumerate() {
                let plan = plan_call_argument_preparation(attrs, i, arg.clone());
                match plan.mode {
                    CallArgumentMode::Evaluate
                        if !self.program.tracing && literal_list(&plan.expr) =>
                    {
                        self.code.push(Instruction::Push(plan.expr));
                    }
                    CallArgumentMode::Evaluate => self.held_child(&plan.expr, i, false)?,
                    CallArgumentMode::Hold | CallArgumentMode::StrippedUnevaluated => {
                        self.code.push(Instruction::Guest(Op::Literal(Held::new(
                            &plan.expr,
                            self.locals,
                        ))))
                    }
                }
            }
            // Reuse B2's compiled accumulator loop when the prepared Fold has
            // a binary literal Function and a List. All argument effects still
            // run before dispatch. Other shapes use the general feedback cursor.
            self.code
                .push(Instruction::Guest(Op::Feedback(name, args.len(), body)));
        } else {
            match (n, args) {
                ("Function", _) if parse_function(expr).is_some() => {
                    self.code.push(Instruction::Guest(Op::Function(Held::new(
                        expr,
                        self.locals,
                    ))));
                }
                (
                    "Sequence" | "Print" | "Times" | "Min" | "Equal" | "Less" | "LessEqual"
                    | "EvenQ" | "OddQ" | "IntegerQ" | "Throw" | "Subtract" | "Divide" | "Length"
                    | "SameQ" | "Reverse" | "Unequal" | "ToUpperCase" | "Power" | "Greater" | "Mod"
                    | "Identity",
                    _,
                ) => {
                    for (i, arg) in args.iter().enumerate() {
                        self.held_child(arg, i, false)?;
                    }
                    self.code
                        .push(Instruction::Guest(Op::Primitive(name, args.len())));
                }
                ("Association", _)
                    if args.iter().all(|arg| {
                        canonical_call_args(arg, "Rule").is_some_and(|a| a.len() == 2)
                            || canonical_call_args(arg, "RuleDelayed").is_some_and(|a| a.len() == 2)
                    }) && self
                        .session
                        .attribute_set_for_symbol(&name)
                        .hold_attribute()
                        == crate::runtime::HoldAttribute::None =>
                {
                    // A literal rule always produces one operand. A computed entry
                    // can produce Sequence and needs ordinary argument preparation.
                    self.argument_range(args)?;
                    self.code
                        .push(Instruction::Guest(Op::Primitive(name, args.len())));
                }
                ("Rule", [lhs, rhs @ Expr::Call { head, .. }])
                    if crate::runtime::expr_is_self_evaluating_atom(lhs)
                        && crate::runtime::is_system_symbol_name(head, "Association") =>
                {
                    // The literal lhs has no preparation work. Compile the nested
                    // constructor into this block so its data depth does not
                    // consume a synthetic function-call budget at every key.
                    let guard = self.guard(name);
                    self.held_child(rhs, 1, false)?;
                    self.code
                        .push(Instruction::Guest(Op::RuleAtKey(lhs.clone())));
                    self.code.push(Instruction::Guest(Op::FinishCall(Held::new(
                        expr,
                        self.locals,
                    ))));
                    self.finish_guard(guard, name);
                }
                _ if super::super::prepared::FAMILY.contains(&n) => {
                    self.code.push(Instruction::Guest(Op::Prepared(Held::new(
                        expr,
                        self.locals,
                    ))));
                }
                ("Stack", []) => self.code.push(Instruction::Guest(Op::Stack)),
                ("Default", _) => {
                    let attrs = self.session.attribute_set_for_symbol(&name);
                    for (i, raw) in args.iter().enumerate() {
                        let plan = plan_call_argument_preparation(attrs, i, raw.clone());
                        if matches!(plan.mode, CallArgumentMode::Evaluate) {
                            self.held_child(&plan.expr, i, false)?;
                        } else {
                            self.code.push(Instruction::Guest(Op::Literal(Held::new(
                                &plan.expr,
                                self.locals,
                            ))));
                        }
                    }
                    self.code.push(Instruction::Guest(Op::Defaults(args.len())));
                }
                ("UpValues" | "DownValues" | "OwnValues", [target]) => {
                    self.code.push(Instruction::Guest(Op::Literal(Held::new(
                        target,
                        self.locals,
                    ))));
                    self.code.push(Instruction::Guest(Op::Primitive(name, 1)));
                }
                ("Input", _) => {
                    self.argument_range(args)?;
                    let start = self.code.len();
                    self.code.push(Instruction::Guest(Op::Input(args.len())));
                    self.code.push(Instruction::Guest(Op::ParseReply));
                    self.record_range(
                        start,
                        super::super::profile::Site::Builtin(name, args.len()),
                    );
                }
                _ if super::super::scope::admits(&name)
                    || self.session.vm_unregistered_head(&name)
                    || self.session.vm_witness_admitted(name)
                    || matches!(n, "If" | "Values" | "Association")
                    || (n == "Map" && self.session.engine.library.is_some()) =>
                {
                    let attrs = self.session.attribute_set_for_symbol(&name);
                    // Heads without an installed handler still have ordinary argument
                    // preparation (e.g. Condition inside an ordinary rank argument).
                    let ordinary = self
                        .session
                        .builtin_dispatch_spec_for_symbol(&name)
                        .is_none_or(|spec| {
                            spec.dispatch == crate::runtime::BuiltinDispatch::Ordinary
                        });
                    let mut splice = Vec::with_capacity(args.len());
                    for (i, raw) in args.iter().enumerate() {
                        let plan = plan_call_argument_preparation(attrs, i, raw.clone());
                        if ordinary && matches!(plan.mode, CallArgumentMode::Evaluate) {
                            if self.program.tracing && attrs.hold_attribute().holds_argument(i) {
                                // Evaluate exposes its first child inside a held operand.
                                // Trace paths still refer to the original expression.
                                self.path.push(i);
                                let result = self.held_child(&plan.expr, 0, false);
                                self.path.pop();
                                result?;
                            } else {
                                self.held_child(&plan.expr, i, false)?;
                            }
                        } else {
                            let held = if ordinary { &plan.expr } else { raw };
                            self.code.push(Instruction::Guest(Op::Literal(Held::new(
                                held,
                                self.locals,
                            ))));
                        }
                        splice.push(ordinary && plan.allow_sequence_splice);
                    }
                    self.code.push(Instruction::Guest(Op::DispatchPrepared(
                        name, splice, ordinary,
                    )));
                    self.code.push(Instruction::Guest(Op::FinishCall(Held::new(
                        expr,
                        self.locals,
                    ))));
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}
