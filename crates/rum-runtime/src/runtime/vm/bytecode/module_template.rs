//! Reusable compiled Module bodies parameterized by their lexical locals.
//!
//! Module substitutes a fresh gensym for every local on each call. A body
//! whose local references all live inside held/unevaluated payloads compiles
//! identically up to those held payloads, which `Held::instantiate` already
//! substitutes from the frame's locals. Keep the compiled block in place and
//! retarget the fresh symbol values per call instead of recompiling it.
use super::reads::{Decisions, Reads};
use super::*;
use crate::runtime::EvalError;
use crate::runtime::kernel_api::FrameRootVisitor;
use crate::runtime::vm::frames::Code;
use crate::runtime::vm::guest::Op;

const MAX_MODULE_TEMPLATES: usize = 8;

#[derive(rum_derive::FrameRootTrace)]
pub(super) struct ModuleTemplate {
    body: Expr,
    symbols: Vec<Symbol>,
    pub(super) block: Block,
    pub(super) active: bool,
    decisions: Decisions,
}

impl Program {
    pub(in crate::runtime::vm) fn module_template_code(
        &mut self,
        s: &Session,
        body: &Expr,
        symbols: &[Symbol],
        values: &[Expr],
        base: usize,
    ) -> Result<Option<Code>, EvalError> {
        if self.tracing
            || self.profile.is_some()
            || s.current_memory_limit.is_some()
            || values.len() != symbols.len()
            || !matches!(body, Expr::Call { .. })
            || super::super::guest::hostable_literal(body)
            || symbols.iter().any(Symbol::is_system)
            || !super::super::guest::unobserved(self, s)
        {
            return Ok(None);
        }
        #[cfg(test)]
        if crate::runtime::vm::machine::probe::observing_turns() {
            return Ok(None);
        }
        let position = self
            .module_templates
            .iter()
            .position(|template| template.body == *body && template.symbols == symbols);
        if let Some(position) = position {
            let template = &self.module_templates[position];
            if template.active {
                // A reentrant call must not replace the active slot's metadata;
                // let its caller compile a substituted block normally.
                return Ok(None);
            }
            let valid = template.decisions.matches(s) && template.block.guards.current(s);
            if valid {
                let before = self.watermark();
                let block = std::mem::take(&mut self.module_templates[position].block);
                self.module_templates[position].active = true;
                let index = before.0;
                self.blocks.push(block);
                self.temporaries.push((index, before.0, before.1));
                return Ok(Some(Code::new(index, base, values.to_vec(), None)));
            }
        }

        let before = self.watermark();
        let parameters: Vec<Parameter> = symbols.iter().copied().map(Parameter::Named).collect();
        let mut decisions = Decisions::default();
        let compiled = {
            let mut reads = Reads::recording(s, &mut decisions);
            self.block(&mut reads, body, &parameters, false, true)
        };
        let index = match compiled {
            Ok(index) => index,
            Err(_) => {
                self.truncate_to(before);
                return Ok(None);
            }
        };
        if self.blocks.len() != before.0 + 1
            || index != before.0
            || self.definitions.len() != before.1
        {
            self.truncate_to(before);
            return Ok(None);
        }
        if block_references_local_directly(&self.blocks[index], symbols) {
            self.truncate_to(before);
            return Ok(None);
        }
        let slot = position.unwrap_or(self.module_templates.len());
        let cacheable = decisions.reusable()
            && (position.is_some() || self.module_templates.len() < MAX_MODULE_TEMPLATES);
        if !cacheable {
            self.truncate_to(before);
            return Ok(None);
        }
        let mut block = self.blocks.remove(index);
        block.template_tag = Some(slot);
        let template = ModuleTemplate {
            body: body.clone(),
            symbols: symbols.to_vec(),
            block,
            active: true,
            decisions,
        };
        if let Some(position) = position {
            self.module_templates[position] = template;
        } else {
            self.module_templates.push(template);
        }
        let block = std::mem::take(&mut self.module_templates[slot].block);
        self.blocks.push(block);
        self.temporaries.push((before.0, before.0, before.1));
        Ok(Some(Code::new(before.0, base, values.to_vec(), None)))
    }

    pub(in crate::runtime::vm) fn visit_template_capacity(
        &self,
        visitor: &mut dyn FrameRootVisitor,
    ) {
        visitor.visit_vm_capacity(
            self.module_templates.capacity(),
            size_of::<ModuleTemplate>(),
        );
        for template in &self.module_templates {
            visitor.visit_vm_capacity(template.symbols.capacity(), size_of::<Symbol>());
            visit_block_capacity(&template.block, visitor);
        }
    }
}

fn visit_block_capacity(block: &Block, visitor: &mut dyn FrameRootVisitor) {
    fn vector<T>(v: &Vec<T>, visitor: &mut dyn FrameRootVisitor) {
        visitor.visit_vm_capacity(v.capacity(), size_of::<T>());
    }
    vector(&block.code, visitor);
    block.guards.visit_capacity(visitor);
    vector(&block.completions, visitor);
    vector(&block.sources, visitor);
    vector(&block.operand_depths, visitor);
    vector(&block.parameters, visitor);
    for (_, _, source) in &block.completions {
        vector(&source.parameters, visitor);
    }
    for instruction in block {
        match instruction {
            Instruction::Guest(op) => op.visit_capacity(visitor),
            Instruction::TracePass(path) | Instruction::Each(_, _, path) => vector(path, visitor),
            Instruction::Residual(held, _, _)
            | Instruction::EvaluateHeld(held, _)
            | Instruction::InvalidConditional(_, held) => vector(&held.parameters, visitor),
            Instruction::Reject(message) => visitor.visit_vm_capacity(message.capacity(), 1),
            _ => (),
        }
    }
}

/// Direct evaluated occurrences of a Module local compile to `LocalEval`,
/// which evaluates the fresh symbol bound to the slot; held occurrences ride
/// the Named parameter substitution. A local head's dynamic plan has not
/// been selected, so `EvaluateHeld` and raw `Local` slots still decline.
fn block_references_local_directly(block: &Block, symbols: &[Symbol]) -> bool {
    fn expr_uses(expr: &Expr, symbols: &[Symbol]) -> bool {
        match expr {
            Expr::Atom(Atom::Symbol(symbol)) => symbols.contains(symbol),
            Expr::Atom(_) => false,
            Expr::Call { head, args } => {
                expr_uses(head, symbols) || args.iter().any(|arg| expr_uses(arg, symbols))
            }
        }
    }
    block.iter().any(|instruction| match instruction {
        Instruction::Local(_) | Instruction::EvaluateHeld(..) => true,
        Instruction::Push(expr) | Instruction::Guest(Op::RuleAtKey(expr)) => {
            expr_uses(expr, symbols)
        }
        Instruction::Call(name)
        | Instruction::Plus(name, _)
        | Instruction::List(name, _, _)
        | Instruction::InvalidConditional(name, _)
        | Instruction::Guard(name, _) => symbols.contains(name),
        Instruction::Guest(
            Op::UserCall(name, _)
            | Op::Build(name, _, _)
            | Op::Primitive(name, _)
            | Op::DispatchPrepared(name, _, _)
            | Op::Feedback(name, _, _),
        ) => symbols.contains(name),
        _ => false,
    })
}

impl Program {
    /// A tagged block can outlive its original observation mode or guards.
    /// Recheck here, after the real call, and require the current Module's
    /// sole gensym, not just a symbol with a generated-looking spelling.
    pub(in crate::runtime::vm) fn compare_template_call(
        &self,
        s: &Session,
        block: &Block,
        locals: &[Expr],
        source: &Held,
        result: &Expr,
    ) -> Option<super::super::control::CallComparison> {
        let [Expr::Atom(Atom::Symbol(fresh))] = locals else {
            return None;
        };
        let [activation] = s.module_activations.as_slice() else {
            return None;
        };
        if activation.gensyms.as_slice() != [*fresh]
            || source.parameters != block.parameters
            || !block.guards.current(s)
            || s.engine.in_native_segment()
            || s.resuming_suspension.is_some()
            || s.pending_suspension_generation().is_some()
            || s.abandonment_active
            || !super::super::guest::unobserved(self, s)
            || rum_core::repr_profile_enabled()
        {
            return None;
        }
        #[cfg(test)]
        if super::super::machine::probe::observing_turns()
            || super::super::machine::probe::POLL_HOOK.get().is_some()
        {
            return None;
        }
        #[cfg(any(test, feature = "test-continuation-slots"))]
        if !s.engine.debug.observers.is_empty() {
            return None;
        }
        source.compare_symbol_chain(fresh, result)
    }
}

#[cfg(test)]
mod completion;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::native_stack_guard::NativeStackEntry;
    use crate::runtime::test_builtins;
    use crate::runtime::vm::control::tests::take_counts;
    use crate::runtime::vm::machine::Machine;

    fn list_items(expr: &Expr) -> &[Expr] {
        let Expr::Call { args, .. } = expr else {
            panic!("expected list, got {expr:?}");
        };
        args.as_ref()
    }

    #[test]
    fn repeated_module_held_body_reuses_template_with_distinct_gensyms() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        let expr = s
            .lower_text("Reap[Do[Module[{x = 1}, Sow[Hold[x]]], {4}]]")
            .unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        m.program.observed_body = Some((s.lower_text("Sow[Hold[x]]").unwrap(), 0, 0));
        take_counts();
        let value = m.run_until_input(&mut s).unwrap();
        let counts = take_counts();
        let (watched, builds, _) = m.program.observed_body.as_ref().unwrap();
        assert!(watched == &s.lower_text("Sow[Hold[x]]").unwrap());
        assert_eq!(*builds, 1);
        assert_eq!(m.program.module_templates.len(), 1);
        let outer = list_items(&value);
        assert_eq!(outer.len(), 2);
        let groups = list_items(&outer[1]);
        let [planted] = groups else {
            panic!("expected one Reap pattern group");
        };
        let values = list_items(planted);
        assert_eq!(values.len(), 4);
        let Expr::Atom(Atom::Symbol(x_symbol)) = s.lower_text("x").unwrap() else {
            panic!("expected the literal local symbol");
        };
        let mut names = Vec::new();
        for value in values {
            let Expr::Call { head, args } = value else {
                panic!("expected Hold, got {value:?}");
            };
            assert_eq!(head.as_ref(), &system_expr("Hold"));
            let [Expr::Atom(Atom::Symbol(symbol))] = args.as_ref() else {
                panic!("expected held gensym, got {value:?}");
            };
            assert_ne!(*symbol, x_symbol);
            names.push(symbol.name().to_string());
            let release = Expr::call(system_expr("ReleaseHold"), vec![value.clone()]);
            assert_eq!(s.evaluate(release).unwrap(), Expr::small_integer(1));
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 4, "each Module call needs a fresh symbol");
        // Each trip finishes the actual Hold (equal) and Sow (changed).
        assert_eq!(counts, (0, 4, 4), "source rebuilds, equal, changed");
    }

    #[test]
    fn reentrant_use_of_active_template_falls_back_until_release() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        let entry = s.lower_text("1").unwrap();
        let body = s.lower_text("Sow[Hold[x]]").unwrap();
        let Expr::Atom(Atom::Symbol(x_symbol)) = s.lower_text("x").unwrap() else {
            panic!("expected the local symbol");
        };
        let symbols = [x_symbol];
        let values = [s.lower_text("a").unwrap()];
        let mut m = Machine::new(&s, entry).unwrap();
        let first = m
            .program
            .module_template_code(&s, &body, &symbols, &values, 0)
            .unwrap()
            .expect("first use compiles a template");
        assert_eq!(m.program.module_templates.len(), 1);
        assert!(m.program.module_templates[0].active);
        assert!(m.program.module_templates[0].block.code.is_empty());
        assert!(
            m.program
                .module_template_code(&s, &body, &symbols, &values, 0)
                .unwrap()
                .is_none()
        );
        assert_eq!(m.program.temporaries.len(), 1);
        assert!(m.program.module_templates[0].active);
        assert!(m.program.module_templates[0].block.code.is_empty());
        m.program.release_block(first.block);
        assert!(!m.program.module_templates[0].active);
        assert!(!m.program.module_templates[0].block.code.is_empty());
        let second = m
            .program
            .module_template_code(&s, &body, &symbols, &values, 0)
            .unwrap()
            .expect("released template is reusable");
        assert_eq!(second.block, first.block);
        assert!(m.program.module_templates[0].active);
        assert!(m.program.module_templates[0].block.code.is_empty());
        m.program.release_block(second.block);
    }

    #[test]
    fn module_direct_local_body_reuses_template() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        test_builtins::register_test_arithmetic_builtins(&mut s);
        let expr = s
            .lower_text("Table[Module[{x = 1}, x + y], {y, 3}]")
            .unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        let value = m.run_until_input(&mut s).unwrap();
        assert_eq!(m.program.module_templates.len(), 1);
        let values = list_items(&value);
        assert_eq!(values.len(), 3);
        for (value, expected) in values.iter().zip(["2", "3", "4"]) {
            assert_eq!(value, &s.lower_text(expected).unwrap());
        }
    }

    #[test]
    fn module_direct_local_body_assigns_and_captures_distinct_gensyms() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        test_builtins::register_test_arithmetic_builtins(&mut s);
        let expr = s
            .lower_text("Reap[Table[Module[{x = 0}, Do[x = j, {j, 1, 3}]; Sow[x]; Hold[x]], {4}]]")
            .unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        let value = m.run_until_input(&mut s).unwrap();
        assert_eq!(m.program.module_templates.len(), 1);
        let outer = list_items(&value);
        assert_eq!(outer.len(), 2);
        let holds = list_items(&outer[0]);
        assert_eq!(holds.len(), 4);
        let Expr::Atom(Atom::Symbol(x_symbol)) = s.lower_text("x").unwrap() else {
            panic!("expected the literal local symbol");
        };
        let mut names = Vec::new();
        for value in holds {
            let Expr::Call { args, .. } = value else {
                panic!("expected Hold, got {value:?}");
            };
            let [Expr::Atom(Atom::Symbol(symbol))] = args.as_ref() else {
                panic!("expected held gensym, got {value:?}");
            };
            assert_ne!(*symbol, x_symbol);
            names.push(symbol.name().to_string());
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 4, "each Module call needs a fresh symbol");
        let groups = list_items(&outer[1]);
        let [planted] = groups else {
            panic!("expected one Reap pattern group");
        };
        let sown = list_items(planted);
        let three = s.lower_text("3").unwrap();
        assert_eq!(sown, &[three.clone(), three.clone(), three.clone(), three]);
    }

    #[test]
    fn repeated_block_body_reuses_template() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        test_builtins::register_test_arithmetic_builtins(&mut s);
        let expr = s.lower_text("Table[Block[{x = 1}, x + 1], {4}]").unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        m.program.observed_body = Some((s.lower_text("x + 1").unwrap(), 0, 0));
        let value = m.run_until_input(&mut s).unwrap();
        let (_, builds, _) = m.program.observed_body.as_ref().unwrap();
        assert_eq!(*builds, 1);
        assert_eq!(m.program.module_templates.len(), 1);
        let two = s.lower_text("2").unwrap();
        assert_eq!(
            list_items(&value),
            &[two.clone(), two.clone(), two.clone(), two]
        );
    }

    #[test]
    fn block_template_rechecks_changed_dynamic_bindings() {
        let _entry = NativeStackEntry::enter();
        let mut s = Session::new_suspension_vm();
        test_builtins::register_test_control_builtins(&mut s);
        test_builtins::register_test_arithmetic_builtins(&mut s);
        let expr = s
            .lower_text("Table[Block[{x = i}, x + 1], {i, 1, 3}]")
            .unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        let value = m.run_until_input(&mut s).unwrap();
        assert_eq!(m.program.module_templates.len(), 1);
        let values = list_items(&value);
        for (value, expected) in values.iter().zip(["2", "3", "4"]) {
            assert_eq!(value, &s.lower_text(expected).unwrap());
        }
    }
}
