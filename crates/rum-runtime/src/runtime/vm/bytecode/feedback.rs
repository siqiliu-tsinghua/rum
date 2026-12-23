use super::*;
use crate::runtime::vm::{
    guest::{Op, plan_argument},
    routes::{Descriptor, Owner},
};
use crate::runtime::{AttributeSet, CallArgumentMode, parse_function};

impl Compiler<'_, '_> {
    pub(super) fn emit_list(
        &mut self,
        name: Symbol,
        expr: &Expr,
        args: &[Expr],
    ) -> Result<(), EvalError> {
        // Preserve the ordinary inline List instruction and its completion
        // boundary (including the stability cache read). Its completion also
        // supplies the source if an earlier expression changes List's plan.
        let ordinary = !scalar_literals(args);
        if ordinary
            && (!self.reads.attributes(name).is_empty()
                || args
                    .iter()
                    .any(|arg| crate::runtime::unevaluated_wrapper_arg(arg).is_some()))
        {
            return self.emit_build(name, expr, args);
        }
        let start = self.code.len();
        for (i, arg) in args.iter().enumerate() {
            let arg_start = self.code.len();
            // An operand refusal must not reject the entire List before a
            // newly selected hold can suppress that operand.
            if ordinary {
                self.held_child(arg, i, false)?;
            } else {
                self.child(arg, i, false)?;
            }
            self.record_range(arg_start, super::super::profile::Site::Argument);
        }
        self.record_range(start, super::super::profile::Site::Arguments);
        self.code
            .push(Instruction::List(name, args.len(), ordinary));
        self.code
            .completions
            .push((start, self.code.code.len(), Held::new(expr, self.locals)));
        Ok(())
    }

    // A nested direct build must reach held_child without a frame here.
    #[inline(always)]
    fn active_operand(
        &mut self,
        attrs: AttributeSet,
        i: usize,
        expr: &Expr,
    ) -> Result<(), EvalError> {
        if self.program.tracing && attrs.hold_attribute().holds_argument(i) {
            // Evaluate exposes its first child inside a held operand.
            self.path.push(i);
            let result = self.argument(expr, 0);
            self.path.pop();
            result
        } else {
            self.argument(expr, i)
        }
    }

    fn finish_call(&mut self, expr: &Expr) {
        self.code.push(Instruction::Guest(Op::FinishCall(Held::new(
            expr,
            self.locals,
        ))));
    }

    fn literal_operand(&mut self, expr: &Expr) {
        self.code.push(Instruction::Guest(Op::Literal(Held::new(
            expr,
            self.locals,
        ))));
    }

    /// A scalar ownvalue has no attributes, definitions or handler. No stage
    /// consumes a direct Unevaluated here. Only splicing its raw Sequence can
    /// remove the position to which the wrapper would be restored.
    pub(super) fn scalar_data(
        &mut self,
        expr: &Expr,
        head: &Expr,
        args: &[Expr],
    ) -> Result<(), EvalError> {
        self.code.push(Instruction::Push(head.clone()));
        let start = self.code.len();
        for (i, raw) in args.iter().enumerate() {
            if let Some([inner]) = canonical_call_args(raw, "Unevaluated") {
                let value = if canonical_call_args(inner, "Sequence").is_some() {
                    inner
                } else {
                    raw
                };
                self.literal_operand(value);
            } else {
                self.argument(raw, i)?;
            }
        }
        self.record_range(start, super::super::profile::Site::Arguments);
        self.code.push(Instruction::Guest(Op::Apply(args.len())));
        self.finish_call(expr);
        Ok(())
    }

    /// Resolve the head before any operand. The effective attribute read is
    /// guarded only over this preparation, not over earlier guest work.
    pub(super) fn emit_build(
        &mut self,
        name: Symbol,
        expr: &Expr,
        args: &[Expr],
    ) -> Result<(), EvalError> {
        let attrs = self.reads.attributes(name);
        let head = self.code.len();
        self.code
            .push(Instruction::Push(Expr::Atom(Atom::Symbol(name))));
        self.record_range(head, super::super::profile::Site::Head);
        let resolve = self.code.len();
        self.code.push(Instruction::Guest(Op::ResolveBuild(0)));
        let mut slots = Vec::with_capacity(args.len());
        for (i, raw) in args.iter().enumerate() {
            let plan = plan_argument(attrs, i, raw.clone());
            if plan.mode == CallArgumentMode::Evaluate {
                self.active_operand(attrs, i, &plan.expr)?;
            } else {
                // Keep the original wrapper until we know whether a Sequence
                // spliced, or lookup/dispatch consumed the unwrapped argument.
                self.literal_operand(raw);
            }
            slots.push((plan.mode, plan.allow_sequence_splice));
        }
        let end = self.code.len();
        self.record_range(resolve + 1, super::super::profile::Site::Arguments);
        self.code[resolve] = Instruction::Guest(Op::ResolveBuild(end));
        self.has_inline_arguments = true;
        self.code.guards.builds.push((resolve + 1, end));
        self.code
            .push(Instruction::Guest(Op::Build(name, attrs, slots)));
        self.record_range(resolve, super::super::profile::Site::Dispatch);
        self.finish_call(expr);
        Ok(())
    }

    pub(super) fn constructor_escapes(args: &[Expr]) -> bool {
        args.iter().any(|arg| {
            ["Evaluate", "Unevaluated", "Sequence"]
                .iter()
                .any(|wrapper| canonical_call_args(arg, wrapper).is_some())
        })
    }

    /// Only the plain literal Function fits the inline callback ABI. On
    /// attributed Functions or constructor escapes use Map's installed
    /// syntax producer; it needs no cursor driver. FinishCall owns the calls.
    pub(super) fn map_needs_application(&self, args: &[Expr]) -> bool {
        let [function, source] = args else {
            return false;
        };
        canonical_call_args(function, "Function").is_some_and(|parts| {
            !matches!(self.checked_route(Symbol::system("Function")), Ok(Some(d)) if d.opcode == Some("Function"))
                || Self::constructor_escapes(parts)
                || parse_function(function)
                    .is_some_and(|f| parts.len() > 2 || !f.attributes().is_empty())
                // A direct escape belongs to Map's own argument plan.
                // Wrappers on individual elements are checked at application.
                || Self::constructor_escapes(std::slice::from_ref(source))
        })
    }

    // Keep the read itself a distinct instruction, including when a
    // prompt or an option first needs a child evaluation of its own.
    pub(super) fn input_arguments(&mut self, name: Symbol, args: &[Expr]) -> Result<(), EvalError> {
        if args.is_empty() {
            return Ok(());
        }
        let attrs = self.attributes(name);
        let start = self.code.len();
        for (index, raw) in args.iter().enumerate() {
            let plan = plan_argument(attrs, index, raw.clone());
            if plan.mode == CallArgumentMode::Evaluate {
                self.argument(&plan.expr, index)?;
            } else {
                self.code.push(Instruction::Guest(Op::Literal(Held::new(
                    &plan.expr,
                    self.locals,
                ))));
            }
        }
        self.record_range(start, super::super::profile::Site::Arguments);
        Ok(())
    }

    pub(super) fn extended(
        &mut self,
        route: Option<Descriptor>,
        name: Symbol,
        expr: &Expr,
        args: &[Expr],
    ) -> Result<bool, EvalError> {
        let n = name.name();
        if matches!(n, "Part" | "First") {
            self.program.may_select = true;
        }
        let opcode = route.and_then(|d| d.opcode).unwrap_or("");
        if route.is_some_and(|d| d.build)
            || route.is_none() && {
                let session = self.reads.unclassified();
                session.vm_unregistered_head(&name) || session.vm_metadata_head(name)
            }
        {
            self.emit_build(name, expr, args)?;
        } else if route.is_some_and(|d| d.owner == Owner::Feedback && d.issue.is_none())
            && self.reads.feedback(name)
        {
            let body = if let ("Fold", [function, _, _], false) = (n, args, self.program.tracing) {
                match self.callback_block(
                    function,
                    2,
                    #[cfg(test)]
                    name,
                ) {
                    Ok(body) => Some(body),
                    Err(_) => {
                        self.reads.fresh_only();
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
            let start = self.code.len();
            let attrs = self.attributes(name);
            for (i, arg) in args.iter().enumerate() {
                let plan = plan_argument(attrs, i, arg.clone());
                match plan.mode {
                    CallArgumentMode::Evaluate
                        if !self.program.tracing && literal_list(&plan.expr) =>
                    {
                        self.code.push(Instruction::Push(plan.expr));
                    }
                    CallArgumentMode::Evaluate => self.argument(&plan.expr, i)?,
                    CallArgumentMode::Hold | CallArgumentMode::StrippedUnevaluated => {
                        self.code.push(Instruction::Guest(Op::Literal(Held::new(
                            &plan.expr,
                            self.locals,
                        ))))
                    }
                }
            }
            self.record_range(start, super::super::profile::Site::Arguments);
            // Reuse B2's compiled accumulator loop when the prepared Fold has
            // a binary literal Function and a List. All argument effects still
            // run before dispatch. Other shapes use the general feedback cursor.
            self.code
                .push(Instruction::Guest(Op::Feedback(name, args.len(), body)));
        } else {
            match (opcode, args) {
                ("Function", _) if Self::constructor_escapes(args) => {
                    self.emit_build(name, expr, args)?
                }
                ("Function", _) if parse_function(expr).is_some() => {
                    self.code.push(Instruction::Guest(Op::Function(Held::new(
                        expr,
                        self.locals,
                    ))));
                }
                ("Association", _)
                    if args.iter().all(|arg| {
                        canonical_call_args(arg, "Rule").is_some_and(|a| a.len() == 2)
                            || canonical_call_args(arg, "RuleDelayed").is_some_and(|a| a.len() == 2)
                    }) && self.attributes(name).hold_attribute()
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
                    self.finish_guard(guard, name, args.len());
                }
                _ if route.is_some_and(|d| d.owner == Owner::Prepared) => {
                    self.code.push(Instruction::Guest(Op::Prepared(Held::new(
                        expr,
                        self.locals,
                    ))));
                }
                ("Stack", []) => self.code.push(Instruction::Guest(Op::Stack)),
                ("Default", _) => {
                    let attrs = self.attributes(name);
                    for (i, raw) in args.iter().enumerate() {
                        let plan = plan_argument(attrs, i, raw.clone());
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
                    self.input_arguments(name, args)?;
                    self.code.push(Instruction::Guest(Op::Input(args.len())));
                    self.code.push(Instruction::Guest(Op::ParseReply));
                }
                _ if route.is_some_and(|d| d.scoped())
                    || self.reads.unclassified().vm_witness_admitted(name)
                    || self
                        .reads
                        .unclassified()
                        .engine
                        .extension_epoch(name)
                        .is_some()
                    || matches!(
                        opcode,
                        "If" | "CompoundExpression" | "Values" | "Association" | "Scan"
                    )
                    || (opcode == "Map"
                        && (self.reads.library(name) || self.map_needs_application(args))) =>
                {
                    let attrs = self.attributes(name);
                    let ordinary = self.reads.ordinary(name);
                    let arguments = self.code.len();
                    let mut splice = Vec::with_capacity(args.len());
                    for (i, raw) in args.iter().enumerate() {
                        let plan = plan_argument(attrs, i, raw.clone());
                        if ordinary && matches!(plan.mode, CallArgumentMode::Evaluate) {
                            self.active_operand(attrs, i, &plan.expr)?;
                        } else {
                            let held = if ordinary { &plan.expr } else { raw };
                            self.code.push(Instruction::Guest(Op::Literal(Held::new(
                                held,
                                self.locals,
                            ))));
                        }
                        splice.push(ordinary && plan.allow_sequence_splice);
                    }
                    if ordinary {
                        self.record_range(arguments, super::super::profile::Site::Arguments);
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
