use super::*;
use crate::runtime::vm::{feedback::FAMILY, guest::Op};
use crate::runtime::{CallArgumentMode, parse_function, plan_call_argument_preparation};

impl Compiler<'_> {
    pub(super) fn extended(
        &mut self,
        name: Symbol,
        expr: &Expr,
        args: &[Expr],
        top: bool,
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
                    "Association" | "Sequence" | "Print" | "Times" | "Min" | "Equal" | "Less"
                    | "OddQ" | "IntegerQ" | "Throw",
                    _,
                ) => {
                    for (i, arg) in args.iter().enumerate() {
                        self.held_child(arg, i, false)?;
                    }
                    self.code
                        .push(Instruction::Guest(Op::Primitive(name, args.len())));
                }
                ("Rule", [lhs, rhs]) => {
                    let guard = self.guard(name);
                    self.held_child(lhs, 0, false)?;
                    self.held_child(rhs, 1, false)?;
                    self.code.push(Instruction::Guest(Op::Rule));
                    self.finish_guard(guard, name);
                }
                ("Input", _) => {
                    for (i, arg) in args.iter().enumerate() {
                        self.held_child(arg, i, false)?;
                    }
                    self.code.push(Instruction::Guest(Op::Input(args.len())));
                    self.code.push(Instruction::Guest(Op::ParseReply));
                }
                ("Set" | "AddTo" | "AppendTo", [lhs, _]) | ("Increment", [lhs]) => {
                    // Set evaluates its RHS inside the special-form handler.
                    let guard = (n == "Set").then(|| self.guard(name));
                    if let Some(rhs) = args.get(1) {
                        self.held_child(rhs, 1, false)?;
                    }
                    self.code.push(Instruction::Guest(Op::Store(
                        name,
                        Held::new(lhs, self.locals),
                    )));
                    if let Some(guard) = guard {
                        self.finish_guard(guard, name);
                    }
                }
                ("Switch", [subject, rest @ ..]) if !rest.is_empty() && rest.len() % 2 == 0 => {
                    self.child(subject, 0, false)?;
                    self.code.push(Instruction::Guest(Op::Switch(
                        Held::new(expr, self.locals),
                        top,
                    )));
                }
                ("TagSetDelayed", [_, _, _]) => self
                    .code
                    .push(Instruction::Guest(Op::Tag(Held::new(expr, self.locals)))),
                ("Block", [spec, body]) => {
                    let Some([item]) = call_items_with_head(spec, &system_expr("List")) else {
                        return Err(error("expected one Block variable"));
                    };
                    let (symbol, init) = match call_items_with_head(item, &system_expr("Set")) {
                        Some([sym, init]) => (binder(sym)?, Some(init)),
                        _ => (binder(item)?, None),
                    };
                    let guard = self.guard(name);
                    self.code.push(Instruction::Guest(Op::EnterScope(symbol)));
                    if let Some(init) = init {
                        self.path.extend([0, 0]);
                        self.held_child(init, 1, false)?;
                        self.path.truncate(self.path.len() - 2);
                        self.code
                            .push(Instruction::Guest(Op::InitializeScope(symbol)));
                    }
                    self.held_child(body, 1, top)?;
                    self.code.push(Instruction::Guest(Op::ExitScope));
                    self.finish_guard(guard, name);
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}
