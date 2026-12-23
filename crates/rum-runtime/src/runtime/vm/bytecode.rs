//! Compile lowered expressions. Blocks refer to one another by index so guest
//! recursion and nested callbacks never recurse through the Rust interpreter.
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::{EvalError, Session, expr_as_symbol, system_expr};
use rum_core::{Atom, Expr, Symbol};

use super::control::{Branch, Held, Logic};
use super::error;

mod branches;
mod callbacks;
mod feedback;
mod guards;
mod module_template;
pub(super) use guards::{Redirect, Stamp};
mod iterator;
mod reads;
use callbacks::slot_index;
pub(in crate::runtime) use iterator::BodyBlock;
use reads::Reads;

#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(super) enum Parameter {
    Named(Symbol),
    Slot(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Traversal {
    Map,
    Scan,
    Fold,
}

impl Traversal {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Map => "Map",
            Self::Scan => "Scan",
            Self::Fold => "Fold",
        }
    }
}

#[derive(Debug, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Instruction {
    Push(Expr),
    Guest(super::guest::Op),
    Local(usize),
    /// Evaluate the symbol bound to a parameter slot (Module templates).
    LocalEval(usize),
    Discard,
    List(Symbol, usize, bool),
    Plus(Symbol, usize),
    Define(usize),
    Call(Symbol),
    Each(Traversal, usize, Vec<usize>),
    InputString(usize),
    /// Jump over held operands on a denied CompoundExpression.
    Guard(Symbol, usize),
    Jump(usize),
    Branch(Branch),
    Residual(Held, usize, usize),
    InvalidConditional(Symbol, Held),
    EvaluateHeld(Held, bool),
    LogicOperand(Logic, usize, usize),
    LogicResult(Logic, usize),
    Total(usize),
    Reject(String),
    /// An expression's path in the instantiated trace source for this block.
    TracePass(Vec<usize>),
}

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct Definition {
    pub lhs: Expr,
    pub rhs: Expr,
    pub body: usize,
    pub instantiate: bool,
    traced: bool,
}

/// Several nested expressions can return at the same instruction offset.
#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Block {
    #[cfg(test)]
    pub(super) body_listener: Option<super::oracle::Key>,
    #[cfg(test)]
    pub(super) callback_body: bool,
    #[cfg(test)]
    pub(super) callback_apply: Option<(usize, super::oracle::Key)>,
    pub(super) code: Vec<Instruction>,
    pub(super) completions: Vec<(usize, usize, Held)>,
    pub(super) root: Option<Expr>,
    pub(super) sources: Vec<(usize, usize, Expr)>,
    pub(super) parameters: Vec<Parameter>,
    pub(super) operand_depths: Vec<usize>,
    /// Upper bound on this block's root plus inline live levels at any pc.
    pub(super) depth_width: usize,
    pub(super) guards: guards::Guards,
    /// Cache slot marker for a reusable Module body block.
    pub(super) template_tag: Option<usize>,
}

impl std::ops::Deref for Block {
    type Target = Vec<Instruction>;
    fn deref(&self) -> &Self::Target {
        &self.code
    }
}
impl std::ops::DerefMut for Block {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.code
    }
}
impl<'a> IntoIterator for &'a Block {
    type Item = &'a Instruction;
    type IntoIter = std::slice::Iter<'a, Instruction>;
    fn into_iter(self) -> Self::IntoIter {
        self.code.iter()
    }
}

#[derive(Default, rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Program {
    #[cfg(test)]
    pub(in crate::runtime) observed_body: Option<(Expr, usize, usize)>,
    /// Interior counted-Do trips advanced without leaving the scope frame.
    #[cfg(test)]
    pub(in crate::runtime) interior_advances: usize,
    /// Checked hosted body deliveries in an iterator scope.
    #[cfg(test)]
    pub(in crate::runtime) body_deliveries: usize,
    pub blocks: Vec<Block>,
    pub(super) definitions: Vec<Definition>,
    pub(super) temporaries: Vec<(usize, usize, usize)>,
    module_templates: Vec<module_template::ModuleTemplate>,
    pub entry: usize,
    pub(super) max_inline_depth: usize,
    pub(super) source_depth: u16,
    pub(super) tracing: bool,
    /// Negative filter for guarded definitions. Compilation can discard or
    /// cache a block, so a positive answer still requires the live PCs.
    pub(super) may_select: bool,
    /// Headroom at a successful ordinary guarded integer emission (zero until sampled).
    pub(super) scalar_headroom: u32,
    pub(super) profile: Option<Box<super::profile::Plan>>,
}

impl Program {
    pub(in crate::runtime) fn compile(session: &Session, expr: &Expr) -> Result<Self, EvalError> {
        let mut program = Self {
            tracing: session.vm_trace_passes(),
            profile: crate::runtime::profiling::logical::resume_profile_configured()
                .then(Box::default),
            ..Self::default()
        };
        program.entry = program.block(&mut Reads::plain(session), expr, &[], true, false)?;
        Ok(program)
    }

    #[inline(always)]
    pub(in crate::runtime::vm) fn release_block(&mut self, block: usize) {
        if let Some(&(entry, blocks, definitions)) = self.temporaries.last() {
            if entry == block {
                self.temporaries.pop();
                if let Some(released) = self.blocks.get_mut(block) {
                    if let Some(template) = released
                        .template_tag
                        .and_then(|slot| self.module_templates.get_mut(slot))
                    {
                        // A borrowed template owns the slot at its watermark.
                        // Swap it back before truncation drops the placeholder.
                        std::mem::swap(&mut template.block, released);
                        template.active = false;
                    }
                }
                self.truncate_to((blocks, definitions));
            }
        }
    }

    pub(in crate::runtime) fn watermark(&self) -> (usize, usize) {
        (self.blocks.len(), self.definitions.len())
    }

    fn truncate_to(&mut self, (blocks, definitions): (usize, usize)) {
        self.blocks.truncate(blocks);
        if let Some(plan) = &mut self.profile {
            plan.truncate(blocks);
        }
        self.definitions.truncate(definitions);
    }

    fn block(
        &mut self,
        reads: &mut Reads<'_>,
        expr: &Expr,
        locals: &[Parameter],
        top: bool,
        evaluated_locals: bool,
    ) -> Result<usize, EvalError> {
        let checkpoint = self.watermark();
        let guards = guards::Guards::new(reads.session);
        let mut block = Compiler {
            program: self,
            reads,
            locals,
            code: Block {
                guards,
                ..Default::default()
            },
            path: Vec::new(),
            profile_ranges: Vec::new(),
            nesting: 0,
            has_inline_arguments: false,
            evaluated_locals,
        };
        if let Err(error) = block.emit_inner(expr, top) {
            self.truncate_to(checkpoint);
            return Err(error);
        }
        block.record_evaluation(0, expr);
        if matches!(expr, Expr::Call { .. }) {
            block.code.root = Some(expr.clone());
        }
        let ranges = block.profile_ranges;
        let mut code = block.code;
        if block.has_inline_arguments {
            let inline = code.index_arguments();
            self.max_inline_depth = self.max_inline_depth.max(inline);
            code.depth_width = code.depth_width.max(inline);
        }
        code.parameters = locals.to_vec();
        let index = self.blocks.len();
        #[cfg(test)]
        if let Some((watched, builds, _)) = &mut self.observed_body {
            *builds += usize::from(watched == expr);
        }
        self.blocks.push(code);
        if let Some(plan) = &mut self.profile {
            plan.install(index, ranges);
        }
        Ok(index)
    }

    /// The code cache is local to this evaluation. The session's downvalues
    /// select the actual lhs and rhs, including after a redefinition or restore.
    pub(super) fn definition(
        &mut self,
        session: &Session,
        lhs: &Expr,
        rhs: &Expr,
        parameter: Option<Parameter>,
    ) -> Result<usize, EvalError> {
        self.emit_definition(&mut Reads::plain(session), lhs, rhs, parameter)
    }

    fn emit_definition(
        &mut self,
        reads: &mut Reads<'_>,
        lhs: &Expr,
        rhs: &Expr,
        parameter: Option<Parameter>,
    ) -> Result<usize, EvalError> {
        if let Some(id) = self.definitions.iter().position(|d| {
            d.traced == self.tracing
                && &d.lhs == lhs
                && &d.rhs == rhs
                && self.blocks[d.body].guards.current(reads.session)
        }) {
            // A previously installed definition has no emission transcript here.
            reads.fresh_only();
            return Ok(id);
        }
        let body = self.block(reads, rhs, parameter.as_slice(), false, false)?;
        let id = self.definitions.len();
        let instantiate = parameter.is_some() && self.blocks[body].needs_rule_binders();
        self.definitions.push(Definition {
            instantiate,
            lhs: lhs.clone(),
            rhs: rhs.clone(),
            body,
            traced: self.tracing,
        });
        Ok(id)
    }
}

impl Block {
    /// Lexical scopes in a delayed rule need the rule's fresh binders,
    /// not textual substitution of the compiled argument local.
    /// Compute this once at emission. Each's callback is a separate block
    /// with its own lexical slots; it isn't a returned constructor.
    fn needs_rule_binders(&self) -> bool {
        use super::guest::Op;
        self.iter().any(|i| match i {
            Instruction::Guest(Op::Function(_)) => true,
            Instruction::Guest(Op::Build(name, ..)) => name.is_system_name("Function"),
            Instruction::Guest(Op::DispatchPrepared(name, ..)) => {
                name.is_system_name("Module") || name.is_system_name("With")
            }
            Instruction::EvaluateHeld(held, _)
            | Instruction::Guest(Op::Literal(held) | Op::Prepared(held)) => {
                let mut work = vec![&held.expr];
                while let Some(node) = work.pop() {
                    if let Expr::Call { head, args } = node {
                        if expr_as_symbol(head).is_some_and(|name| {
                            name.is_system()
                                && matches!(name.name(), "Function" | "With" | "Module")
                        }) {
                            return true;
                        }
                        work.push(head);
                        work.extend(args.iter());
                    }
                }
                false
            }
            _ => false,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum UnaryPattern<'a> {
    Literal(&'a Expr),
    Blank {
        name: Symbol,
        constraint: Option<&'a Expr>,
    },
}

/// A literal argument has no parameter. A named blank binds only its own rhs.
pub(super) fn unary_pattern(lhs: &Expr) -> Result<UnaryPattern<'_>, EvalError> {
    let Expr::Call { head, args } = lhs else {
        return Err(error("expected a unary definition"));
    };
    binder(head)?;
    let [arg] = args.as_ref() else {
        return Err(error("expected a unary definition"));
    };
    if matches!(
        arg,
        Expr::Atom(Atom::Integer(_) | Atom::String(_) | Atom::Symbol(_))
    ) {
        return Ok(UnaryPattern::Literal(arg));
    }
    if let Some([param, blank]) = canonical_call_args(arg, "Pattern") {
        if let Some(blank_args) = canonical_call_args(blank, "Blank") {
            match blank_args {
                [] => {
                    return Ok(UnaryPattern::Blank {
                        name: binder(param)?,
                        constraint: None,
                    });
                }
                [constraint]
                    if matches!(
                        constraint,
                        Expr::Atom(Atom::Symbol(symbol))
                            if symbol.is_system() && symbol.identity().is_none()
                    ) =>
                {
                    return Ok(UnaryPattern::Blank {
                        name: binder(param)?,
                        constraint: Some(constraint),
                    });
                }
                _ => {}
            }
        }
    }
    Err(error("expected a literal or a named single blank"))
}

/// Recognize a canonical system head without interning its name again.
fn canonical_call_args<'a>(expr: &'a Expr, name: &str) -> Option<&'a [Expr]> {
    let Expr::Call { head, args } = expr else {
        return None;
    };
    let symbol = expr_as_symbol(head)?;
    (symbol.identity().is_none() && symbol.is_system_name(name)).then_some(args)
}

fn scalar_literals(args: &[Expr]) -> bool {
    args.iter()
        .all(|arg| matches!(arg, Expr::Atom(Atom::Integer(_) | Atom::String(_))))
}

fn literal_list(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { head, args }
        if crate::runtime::is_system_symbol_name(head, "List") && scalar_literals(args))
}

fn binder(expr: &Expr) -> Result<Symbol, EvalError> {
    expr_as_symbol(expr)
        .copied()
        .filter(|s| !s.is_system())
        .ok_or_else(|| error("expected a user symbol"))
}

struct Compiler<'a, 's> {
    program: &'a mut Program,
    reads: &'a mut Reads<'s>,
    locals: &'a [Parameter],
    code: Block,
    path: Vec<usize>,
    profile_ranges: Vec<super::profile::Range>,
    nesting: u16,
    has_inline_arguments: bool,
    evaluated_locals: bool,
}

impl Compiler<'_, '_> {
    // Return the exact operand interval for the build guard. Keep this
    // loop in application's frame on the recursive held_child path.
    #[inline]
    fn argument_range(&mut self, args: &[Expr]) -> Result<(usize, usize), EvalError> {
        let start = self.code.len();
        for (i, arg) in args.iter().enumerate() {
            self.argument(arg, i)?;
        }
        self.record_range(start, super::profile::Site::Arguments);
        Ok((start, self.code.len()))
    }

    // Plus and Total propagate emission errors directly. Keep their
    // existing recursive child edge and record each issued argument.
    #[inline(always)]
    fn direct_arguments(&mut self, args: &[Expr]) -> Result<(), EvalError> {
        let start = self.code.len();
        for (i, arg) in args.iter().enumerate() {
            let arg_start = self.code.len();
            self.child(arg, i, false)?;
            self.record_range(arg_start, super::profile::Site::Argument);
        }
        self.record_range(start, super::profile::Site::Arguments);
        Ok(())
    }

    fn record_evaluation(&mut self, start: usize, expr: &Expr) {
        if self.program.profile.is_some() {
            self.record_range(start, super::profile::Site::evaluation(expr));
        }
    }

    #[inline(always)]
    fn argument(&mut self, expr: &Expr, i: usize) -> Result<(), EvalError> {
        let start = self.code.len();
        #[expect(
            clippy::question_mark,
            reason = "explicit propagation preserves the measured release layout on Rust 1.85"
        )]
        if let Err(error) = self.held_child(expr, i, false) {
            return Err(error);
        }
        self.record_range(start, super::profile::Site::Argument);
        Ok(())
    }

    fn record_range(&mut self, start: usize, site: super::profile::Site) {
        if self.program.profile.is_some() {
            self.profile_ranges.push((start, self.code.len(), site));
        }
    }

    /// The head has its own result slot. A speculative operand range is
    /// entered only after checking the actual owner and its hold policy.
    fn application(
        &mut self,
        start: usize,
        expr: &Expr,
        inline: Option<&[Expr]>,
    ) -> Result<(), EvalError> {
        use super::guest::Op;
        self.record_range(start, super::profile::Site::Head);
        let resolve = self.code.len();
        self.code.push(Instruction::Jump(0));
        if let Some(args) = inline {
            let operands = self.argument_range(args)?;
            self.code.guards.builds.push(operands);
            self.code.push(Instruction::Guest(Op::Apply(args.len())));
            self.has_inline_arguments = true;
        }
        let end = self.code.len();
        let source = Held::new(expr, self.locals);
        self.code[resolve] = Instruction::Guest(Op::PrepareArguments(source.clone(), end));
        self.record_range(resolve, super::profile::Site::Dispatch);
        self.code.completions.push((start, end, source));
        Ok(())
    }

    fn literal_definition(&mut self, lhs: &Expr, rhs: &Expr) -> bool {
        let Ok(pattern) = unary_pattern(lhs) else {
            return false;
        };
        let parameter = match pattern {
            UnaryPattern::Literal(arg)
                if matches!(arg, Expr::Atom(Atom::Integer(_) | Atom::String(_))) =>
            {
                None
            }
            UnaryPattern::Blank {
                name,
                constraint: None,
            } => Some(Parameter::Named(name)),
            _ => return false,
        };
        match self
            .program
            .emit_definition(self.reads, lhs, rhs, parameter)
        {
            Ok(id) => {
                self.code.push(Instruction::Define(id));
                true
            }
            Err(_) => {
                self.reads.fresh_only();
                false
            }
        }
    }

    fn child(&mut self, expr: &Expr, index: usize, top: bool) -> Result<(), EvalError> {
        if !self.program.tracing {
            return self.emit(expr, top);
        }
        self.path.push(index);
        let result = self.emit(expr, top);
        self.path.pop();
        result
    }

    fn emit(&mut self, expr: &Expr, top: bool) -> Result<(), EvalError> {
        let start = self.code.len();
        self.nesting = self
            .nesting
            .checked_add(1)
            .ok_or_else(|| error("compiler nesting overflow"))?;
        self.program.source_depth = self.program.source_depth.max(self.nesting);
        self.code.depth_width = self.code.depth_width.max(self.nesting as usize);
        let result = self.emit_inner(expr, top);
        self.nesting -= 1;
        result?;
        self.record_evaluation(start, expr);
        if matches!(expr, Expr::Call { .. }) {
            self.code
                .sources
                .push((start, self.code.code.len(), expr.clone()));
        }
        Ok(())
    }

    fn emit_inner(&mut self, expr: &Expr, top: bool) -> Result<(), EvalError> {
        // Emitting one atomic root has no recursive compiler edge. Keep
        // the physical guard on nested operands, including held literals.
        if self.nesting != 0 || !matches!(expr, Expr::Atom(_)) {
            self.reads.check_stack()?;
        }
        let start = self.code.len();
        let (name, args) = match expr {
            Expr::Atom(Atom::Symbol(name)) => {
                let slot = self
                    .locals
                    .iter()
                    .rposition(|p| *p == Parameter::Named(*name));
                self.code.push(match slot {
                    Some(slot) if self.evaluated_locals => Instruction::LocalEval(slot),
                    Some(slot) => Instruction::Local(slot),
                    None => Instruction::Push(expr.clone()),
                });
                return Ok(());
            }
            Expr::Atom(_) => {
                self.code.push(Instruction::Push(expr.clone()));
                return Ok(());
            }
            Expr::Call { head, args } if crate::runtime::expr_is_self_evaluating_atom(head) => {
                return self.scalar_data(expr, head, args);
            }
            Expr::Call { head, args } if expr_as_symbol(head).is_none() => {
                // Function is a real constructor, not a syntax-based grant.
                // A computed head needs its own trace source (even at arity 0).
                if self.program.tracing {
                    self.code.push(Instruction::EvaluateHeld(
                        Held::new(head, self.locals),
                        false,
                    ));
                } else {
                    self.held_child(head, 0, false)?;
                }
                let inline = self.locals.is_empty()
                    && super::guest::data_owner(head).is_some()
                    && !args
                        .iter()
                        .any(|a| crate::runtime::unevaluated_wrapper_arg(a).is_some());
                return self.application(start, expr, inline.then_some(args));
            }
            Expr::Call { head, args } => (
                expr_as_symbol(head).ok_or_else(|| error("unsupported computed head"))?,
                args.as_ref(),
            ),
        };
        let mut eager = false;
        if !name.is_system() {
            let local = self
                .locals
                .iter()
                .rposition(|slot| *slot == Parameter::Named(*name));
            let inert_args = args.iter().all(|a| {
                crate::runtime::expr_is_self_evaluating_atom(a)
                    || literal_list(a)
                    || expr_as_symbol(a)
                        .is_some_and(|s| self.locals.contains(&Parameter::Named(*s)))
            });
            if local.is_some() || !inert_args {
                let symbol = Expr::Atom(Atom::Symbol(*name));
                self.code.push(if local.is_some() {
                    Instruction::EvaluateHeld(Held::new(&symbol, self.locals), false)
                } else {
                    Instruction::Push(symbol)
                });
                // A lexical head or direct Unevaluated needs the resolved
                // plan, including the alternate argument vector on a miss.
                let inline = local.is_none()
                    && !args
                        .iter()
                        .any(|a| crate::runtime::unevaluated_wrapper_arg(a).is_some());
                return self.application(start, expr, inline.then_some(args));
            }
            self.argument_range(args)?;
            if args.len() == 1 {
                self.code.push(Instruction::Call(*name));
            } else {
                self.code
                    .push(Instruction::Guest(super::guest::Op::UserCall(
                        *name,
                        args.len(),
                    )));
            }
        } else {
            let route = self.checked_route(*name)?;
            let opcode = route.and_then(|d| d.opcode).unwrap_or("");
            eager = route.is_some_and(|d| d.primitive());
            if eager
                && args
                    .iter()
                    .any(|arg| crate::runtime::unevaluated_wrapper_arg(arg).is_some())
            {
                return self.emit_build(*name, expr, args);
            }
            match (opcode, args) {
                // A named slot with no keyed argument is residual data, not
                // a read from the compiled callback's positional locals.
                ("Slot", [Expr::Atom(Atom::String(_))]) => return self.emit_build(*name, expr, args),
                ("Slot", [index]) => {
                    let slot = crate::runtime::expr_as_non_negative_usize(index)
                        .filter(|&i| i > 0)
                        .and_then(|i| slot_index(self.locals, i))
                        .ok_or_else(|| error("unbound function slot"))?;
                    self.code.push(Instruction::Local(slot));
                    return Ok(());
                }
                ("List", _) => return self.emit_list(*name, expr, args),
                ("Derivative", _) => return self.emit_build(*name, expr, args),
                ("Plus", _) => {
                    self.direct_arguments(args)?;
                    self.code.push(Instruction::Plus(*name, args.len()));
                }
                _ if eager => {
                    self.argument_range(args)?;
                    self.code.push(Instruction::Guest(super::guest::Op::Primitive(
                        *name, args.len(),
                    )));
                }
                // A direct escape belongs to HoldAll preparation. It must
                // run before the first held statement, not at its position
                // in the statement sequence. Keep ordinary blocks inline.
                ("CompoundExpression", _) if args.iter().any(|a|
                    crate::runtime::evaluate_wrapper_arg(a).is_some()
                        || crate::runtime::unevaluated_wrapper_arg(a).is_some()) => {
                    self.extended(route, *name, expr, args)?;
                    return Ok(());
                }
                ("CompoundExpression", _) => {
                    let guard = self.guard(*name);
                    self.compound_items(args, top, Some(*name))?;
                    self.finish_guard(guard, *name, args.len());
                }
                ("If", _) if args.iter().any(|arg| matches!(arg, Expr::Call { head, .. }
                    if expr_as_symbol(head).is_some_and(|sym| sym.is_system() && matches!(sym.name(), "Evaluate" | "Unevaluated" | "Sequence")))) => {
                    self.extended(route, *name, expr, args)?;
                    return Ok(());
                }
                ("If", [_, _, ..]) if args.len() <= 4 => self.emit_if(expr, *name, args, top)?,
                ("Which", _) if !args.is_empty() && args.len() % 2 == 0 => {
                    self.emit_which(expr, *name, args, top)?;
                }
                ("If" | "Which", _) => {
                    if name.is_system_name("If") {
                        if let Some(test) = args.first() {
                            self.child(test, 0, false)?;
                        }
                    }
                    self.code.push(Instruction::InvalidConditional(
                        *name,
                        Held::new(expr, self.locals),
                    ));
                }
                ("And" | "Or" | "Nand" | "Nor", _) => {
                    self.emit_logic(*name, args)?;
                }
                ("Total", _) => {
                    self.direct_arguments(args)?;
                    self.code.push(Instruction::Total(args.len()));
                }
                ("SetDelayed", [lhs, rhs])
                    if top && self.locals.is_empty() && self.literal_definition(lhs, rhs) => {}
                ("Map", [function, source])
                    if !self.map_needs_application(args)
                        && (!self.reads.library(*name)
                            || canonical_call_args(function, "Function").is_some()) => {
                    self.emit_traversal(*name, Traversal::Map, args.len(), function, None, source)?;
                    return Ok(());
                }
                ("Scan", [function, source, ..]) if self.inline_scan(*name, args) => {
                    self.emit_traversal(*name, Traversal::Scan, args.len(), function, None, source)?;
                    return Ok(());
                }
                ("Fold", [function, seed, source]) if !self.reads.feedback(*name) => {
                    self.emit_traversal(*name, Traversal::Fold, args.len(), function, Some(seed), source)?;
                    return Ok(());
                }
                ("InputString", _) => {
                    self.input_arguments(*name, args)?;
                    self.code.push(Instruction::InputString(args.len()));
                }
                _ if self.extended(route, *name, expr, args)? => {
                    if matches!(
                        self.code.last(),
                        Some(Instruction::Guest(
                            super::guest::Op::Prepared(_) | super::guest::Op::FinishCall(_)
                        ))
                    ) {
                        return Ok(());
                    }
                    if matches!(
                        self.code.last(),
                        Some(Instruction::Guest(
                            super::guest::Op::Feedback(..) | super::guest::Op::LiteralFold(..)
                        ))
                    ) {
                        self.code
                            .push(Instruction::Guest(super::guest::Op::FinishCall(Held::new(
                                expr,
                                self.locals,
                            ))));
                        return Ok(());
                    }
                }
                _ => {
                    return Err(error(&format!(
                        "unsupported call {name} with {} arguments in this position",
                        args.len()
                    )));
                }
            }
        }
        // A terminal user call still participates in fixed point / stability
        // invalidation even when its operands needed no preparation. Nested
        // literal operands retain their compact instruction schedule.
        if top && !name.is_system()
            || name.is_system_name("CompoundExpression")
            || matches!(self.code.last(), Some(Instruction::LogicResult(..)))
            || eager && !(name.is_system_name("Print") && scalar_literals(args))
        {
            let end = self.code.len();
            self.code
                .completions
                .push((start, end, Held::new(expr, self.locals)));
        } else if self.program.tracing {
            self.code.push(Instruction::TracePass(self.path.clone()));
        }
        Ok(())
    }
}
