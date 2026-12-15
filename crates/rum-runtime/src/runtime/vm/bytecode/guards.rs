//! A registration is not an evaluation epoch (setting an ownvalue is normal
//! guest work). Validate in-flight selected ranges after a registration, not
//! every arm of an If, and don't confuse a different symbol with this one.
use super::*;
use crate::runtime::{AttributeSet, vm::routes::descriptor};

#[derive(Clone, Copy, Default, PartialEq, Eq, FrameRootTrace)]
pub(in crate::runtime::vm) struct Stamp(u64, u64);
impl Stamp {
    pub(in crate::runtime::vm) fn new(s: &Session) -> Self {
        Self(s.engine.generation(), s.attribute_revision)
    }
}

#[derive(Default, FrameRootTrace)]
pub(in crate::runtime::vm) struct Guards {
    at: Stamp,
    attributes: Vec<(Symbol, AttributeSet)>,
    // Inclusive ranges, from the first operand to its Build or inline
    // Apply. At entry we can still select a fresh plan under live attributes.
    pub(super) builds: Vec<(usize, usize)>,
}

impl Guards {
    pub(super) fn new(s: &Session) -> Self {
        Self {
            at: Stamp::new(s),
            attributes: Vec::new(),
            builds: Vec::new(),
        }
    }
    pub(in crate::runtime::vm) fn current(&self, s: &Session) -> bool {
        self.at == Stamp::new(s)
    }
    pub(in crate::runtime::vm) fn current_at(&self, stamp: Stamp) -> bool {
        self.at == stamp
    }
    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.builds.capacity(), size_of::<(usize, usize)>());
        v.visit_vm_capacity(
            self.attributes.capacity(),
            size_of::<(Symbol, AttributeSet)>(),
        );
    }
}

impl Stamp {
    pub(in crate::runtime::vm) fn check_binding(
        self,
        s: &Session,
        name: &Symbol,
    ) -> Result<(), EvalError> {
        if self.0 != s.engine.generation() && name.is_system() {
            let stale = match descriptor(name) {
                Some(d) => s.engine.head_generation(d) > self.0,
                // No table slot: an absent-head decision cannot grant a
                // subsequent real registration or a newly bound test adapter.
                None => {
                    #[cfg(any(test, feature = "test-continuation-slots"))]
                    let witness = s.vm_witness_epoch(*name);
                    #[cfg(not(any(test, feature = "test-continuation-slots")))]
                    let witness = None;
                    match witness
                        .or_else(|| s.engine.extension_epoch(*name))
                        .or_else(|| s.engine.metadata_epoch(*name))
                    {
                        Some(epoch) => epoch > self.0,
                        None => s.builtin_dispatch_spec_for_symbol(name).is_some(),
                    }
                }
            };
            if stale {
                return Err(error(&format!("stale VM binding for {name}")));
            }
        }
        Ok(())
    }
}

impl Guards {
    fn check_head(&self, s: &Session, name: &Symbol) -> Result<(), EvalError> {
        self.at.check_binding(s, name)?;
        if self.at.1 != s.attribute_revision {
            let incompatible = match self.attributes.iter().find(|(n, _)| n == name) {
                Some((_, attrs)) => {
                    // Apply the same Protected normalization as dispatch.
                    let mut recorded = *attrs;
                    let mut actual = s.attribute_set_for_symbol(name);
                    if recorded != actual
                        && descriptor(name).is_some_and(|d| d.ignores_protection())
                    {
                        recorded.remove(crate::runtime::Attribute::Protected);
                        actual.remove(crate::runtime::Attribute::Protected);
                    }
                    actual != recorded
                }
                None => descriptor(name).is_some_and(|d| {
                    // Eager primitives have a completion range below. Like
                    // List, they can replan at entry, never halfway through.
                    d.opcode.is_some()
                        && !d.primitive()
                        && s.builtin_dispatch_spec_for_symbol(name)
                            .is_some_and(|spec| {
                                !super::super::dispatch::attributes_match(s, *name, Some(d), spec)
                            })
                }),
            };
            if incompatible {
                return Err(error(&format!("stale VM argument preparation for {name}")));
            }
        }
        Ok(())
    }
    pub(in crate::runtime::vm) fn needs_replan(&self, s: &Session, name: &Symbol) -> bool {
        self.at.1 != s.attribute_revision
            && s.builtin_dispatch_spec_for_symbol(name)
                .is_some_and(|spec| {
                    !super::super::dispatch::attributes_match(s, *name, descriptor(name), spec)
                })
    }
    fn check_source(&self, s: &Session, source: &Expr) -> Result<(), EvalError> {
        if let Expr::Call { head, args } = source {
            if let Some(name) = expr_as_symbol(head) {
                // A direct Function either issues its literal constructor
                // (rechecked before issue) or has its own Build range. An
                // embedded traversal callback has no such opportunity.
                if name.is_system_name("Function") {
                    return self.at.check_binding(s, name);
                }
                self.check_head(s, name)?;
                // Keep the constructor binding pinned while the collection
                // is evaluated, including on the syntax-producing Map route.
                if name.is_system() && matches!(name.name(), "Map" | "Scan" | "Fold") {
                    if let Some(Expr::Call { head, .. }) = args.first() {
                        if let Some(f) =
                            expr_as_symbol(head).filter(|f| f.is_system_name("Function"))
                        {
                            if name.is_system_name("Map") {
                                // Only the compiled Map range has no separate
                                // constructor issue site (see check_selected).
                                self.at.check_binding(s, f)?;
                            } else {
                                self.check_head(s, f)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Compiler<'_, '_> {
    /// Refuse an incompatible specialization *before* preparing arguments
    /// using its old ABI. No grant here can execute a downstream replacement.
    pub(super) fn checked_route(
        &self,
        name: Symbol,
    ) -> Result<Option<super::super::routes::Descriptor>, EvalError> {
        use super::super::routes::{Owner, State};
        let route = descriptor(&name);
        let Some(d) = route else { return Ok(None) };
        let s = self.reads.session;
        let spec = s.builtin_dispatch_spec_for_symbol(&name);
        match s.engine.state(route, spec) {
            State::Replaced => {
                if s.vm_witness_admitted(name)
                    || s.engine.extension_epoch(name).is_some()
                    || s.vm_metadata_head(name)
                {
                    // No opcode, callback speculation, or canonical preparation.
                    return Ok(None);
                }
                return Err(error(&format!(
                    "unsupported handler or attributes for {}",
                    name.name()
                )));
            }
            State::Absent if spec.is_none() && s.vm_unregistered_head(&name) => return Ok(None),
            _ => (),
        }
        if d.build {
            s.vm_build_spec(name)?;
            return Ok(route);
        }
        if d.owner == Owner::Structural && spec.is_some_and(|spec| spec.handler.is_some()) {
            return Err(error(&format!(
                "unsupported handler on structural form {name}"
            )));
        }
        // Prepared calls prepare arguments under the live attributes at issue;
        // dispatch::admit_route still checks the installed spec there.
        if d.opcode.is_some()
            && d.owner != Owner::Structural
            && d.owner != Owner::Prepared
            && spec
                .is_some_and(|spec| !super::super::dispatch::attributes_match(s, name, route, spec))
        {
            if d.primitive() || d.opcode == Some("Function") {
                // Suppress only the specialization. The actual route must
                // still own a canonical ordinary Build ABI.
                s.vm_build_spec(name)?;
                let mut live = d;
                live.build = true;
                live.opcode = None;
                return Ok(Some(live));
            }
            return Err(error(&format!(
                "unsupported handler or attributes for {}",
                name.name()
            )));
        }
        Ok(route)
    }

    pub(super) fn attributes(&mut self, name: Symbol) -> AttributeSet {
        let attrs = self.reads.attributes(name);
        let reads = &mut self.code.guards.attributes;
        if !reads.iter().any(|(n, _)| *n == name) {
            reads.push((name, attrs));
        }
        attrs
    }
}

pub(in crate::runtime::vm) enum Redirect<'a> {
    Completion(usize),
    Map(&'a Expr, usize),
}

impl Block {
    /// A redirect requests live preparation of a compact call at entry.
    /// Waiting callers cannot redirect an operand they have already issued.
    #[inline]
    pub(in crate::runtime::vm) fn check_issue(
        &self,
        s: &Session,
        pc: usize,
    ) -> Result<Option<Redirect<'_>>, EvalError> {
        if self.guards.current(s) {
            return Ok(None);
        }
        self.check_selected(s, pc)
    }
    #[inline]
    pub(in crate::runtime::vm) fn check_issue_at(
        &self,
        s: &Session,
        pc: usize,
        stamp: Stamp,
    ) -> Result<Option<Redirect<'_>>, EvalError> {
        if self.guards.current_at(stamp) {
            return Ok(None);
        }
        self.check_selected(s, pc)
    }
    #[cold]
    fn check_selected(&self, s: &Session, pc: usize) -> Result<Option<Redirect<'_>>, EvalError> {
        let selected = self.root.iter().map(|root| (0, self.len(), root)).chain(
            self.sources
                .iter()
                .rev()
                .filter(|(a, b, _)| *a <= pc && pc < *b)
                .map(|(a, b, e)| (*a, *b, e)),
        );
        let mut map = None;
        for (start, end, expr) in selected {
            self.guards.check_source(s, expr)?;
            // Only Each consumes an embedded Function without evaluating
            // the constructor. Replan the whole Map before its collection,
            // never replay the collection or a completed callback.
            if let Some(Instruction::Each(Traversal::Map, ..)) = self.get(end.saturating_sub(1)) {
                if let Some([Expr::Call { head, .. }, _]) = canonical_call_args(expr, "Map") {
                    if let Some(f) = expr_as_symbol(head).filter(|n| n.is_system_name("Function")) {
                        if self.guards.needs_replan(s, f) {
                            if start != pc {
                                return Err(error("stale VM argument preparation for Function"));
                            }
                            map.get_or_insert(Redirect::Map(expr, end));
                        }
                    }
                }
            }
        }
        for &(first, end) in &self.guards.builds {
            if first <= pc && pc <= end {
                use super::super::guest::Op;
                // PrepareArguments enters this range only on a verified
                // non-holding owner. Redirects skip it entirely.
                if let Some(Instruction::Guest(Op::PrepareArguments(source, _))) =
                    self.get(first - 1)
                {
                    let Expr::Call { head, .. } = &source.expr else {
                        return Err(error("invalid inline call source"));
                    };
                    if let Some(base) = super::super::guest::data_owner(head) {
                        self.guards.at.check_binding(s, &base)?;
                        if s.attribute_set_for_symbol(&base)
                            .contains(crate::runtime::Attribute::SubValuesHoldAll)
                        {
                            return Err(error(&format!(
                                "stale VM argument preparation for {base}"
                            )));
                        }
                        continue;
                    }
                    let name =
                        expr_as_symbol(head).ok_or_else(|| error("invalid inline call head"))?;
                    // Flat/Orderless/Listable are read live at Apply.
                    let actual = s.attribute_set_for_symbol(name);
                    if actual.hold_attribute() != crate::runtime::HoldAttribute::None
                        || actual.sequence_hold()
                    {
                        return Err(error(&format!("stale VM argument preparation for {name}")));
                    }
                    continue;
                }
                if self.guards.at.1 == s.attribute_revision {
                    continue;
                }
                let Some(Instruction::Guest(Op::Build(name, attrs, _))) = self.get(end) else {
                    return Err(error("invalid VM build range"));
                };
                // Changing write protection alone cannot invalidate a
                // held operand. A changed registration was checked above.
                let mut actual = s.attribute_set_for_symbol(name);
                let mut recorded = *attrs;
                use crate::runtime::{Attribute, HoldAttribute};
                actual.remove(Attribute::Protected);
                recorded.remove(Attribute::Protected);
                // A guest Evaluate escape may release the enclosing
                // data hold. The captured (more restrictive) plan cannot
                // expose new work. Only pure data can finish this way:
                // no consumer sees stale arguments, and FinishCall
                // revisits the result under the released attributes.
                if recorded != actual
                    && actual.hold_attribute() == HoldAttribute::None
                    && !s.has_up_value_definitions
                    && s.definitions.get(name).is_none_or(|d| d.is_empty())
                    && s.vm_build_spec(*name)?.is_none()
                {
                    for hold in [
                        Attribute::HoldFirst,
                        Attribute::HoldRest,
                        Attribute::HoldAll,
                    ] {
                        recorded.remove(hold);
                    }
                }
                if recorded != actual {
                    return Err(error(&format!("stale VM argument preparation for {name}")));
                }
            }
        }
        if self.guards.at.1 != s.attribute_revision {
            // Outermost first: a new hold can suppress an inner call entirely.
            // Eager instructions were emitted with the installed attributes;
            // compact non-literal Lists were emitted under empty attributes.
            for (i, (start, end, source)) in self.completions.iter().enumerate().rev() {
                // A displaced Map also displaces its collection's ranges.
                if matches!(map, Some(Redirect::Map(_, outer)) if *end < outer) {
                    break;
                }
                if *start <= pc && pc < *end {
                    if let Some(
                        Instruction::Plus(name, _)
                        | Instruction::Guest(super::super::guest::Op::Primitive(name, _)),
                    ) = self.get(end - 1)
                    {
                        let route = descriptor(name);
                        // The enclosing CompoundExpression can end at this
                        // very instruction. It does not own the operand plan.
                        if route.is_some_and(|d| d.primitive())
                            && canonical_call_args(&source.expr, name.name()).is_some()
                            && self.guards.needs_replan(s, name)
                        {
                            if pc != *start {
                                return Err(error(&format!(
                                    "stale VM argument preparation for {name}"
                                )));
                            }
                            return Ok(Some(Redirect::Completion(i)));
                        }
                    }
                    if let Some(Instruction::List(name, _, true)) = self.get(end - 1) {
                        let mut attrs = s.attribute_set_for_symbol(name);
                        attrs.remove(crate::runtime::Attribute::Protected);
                        if !attrs.is_empty() && canonical_call_args(&source.expr, "List").is_some()
                        {
                            if pc != *start {
                                return Err(error("stale VM argument preparation for List"));
                            }
                            return Ok(Some(Redirect::Completion(i)));
                        }
                    }
                }
            }
        }
        Ok(map)
    }
}
