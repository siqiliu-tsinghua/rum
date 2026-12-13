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
}

impl Guards {
    pub(super) fn new(s: &Session) -> Self {
        Self {
            at: Stamp::new(s),
            attributes: Vec::new(),
        }
    }
    pub(in crate::runtime::vm) fn current(&self, s: &Session) -> bool {
        self.at == Stamp::new(s)
    }
    pub(in crate::runtime::vm) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(
            self.attributes.capacity(),
            size_of::<(Symbol, AttributeSet)>(),
        );
    }
    fn check_head(&self, s: &Session, name: &Symbol) -> Result<(), EvalError> {
        if self.at.0 != s.engine.generation() && name.is_system() {
            let stale = match descriptor(name) {
                Some(d) => s.engine.head_generation(d) > self.at.0,
                // No table slot: an absent-head decision cannot grant a
                // subsequent real registration or a newly bound test adapter.
                None => {
                    #[cfg(any(test, feature = "test-continuation-slots"))]
                    let witness = s.vm_witness_epoch(*name);
                    #[cfg(not(any(test, feature = "test-continuation-slots")))]
                    let witness = None;
                    match witness.or_else(|| s.engine.extension_epoch(*name)) {
                        Some(epoch) => epoch > self.at.0,
                        None => s.builtin_dispatch_spec_for_symbol(name).is_some(),
                    }
                }
            };
            if stale {
                return Err(error(&format!("stale VM binding for {name}")));
            }
        }
        if self.at.1 != s.attribute_revision {
            let incompatible = match self.attributes.iter().find(|(n, _)| n == name) {
                Some((_, attrs)) => {
                    // Dispatch ignores the Protected bit on a scoped route, and
                    // it never affects argument preparation. Match that
                    // normalization here so Unprotect alone is not stale.
                    let mut recorded = *attrs;
                    let mut actual = s.attribute_set_for_symbol(name);
                    if recorded != actual && descriptor(name).is_some_and(|d| d.scoped()) {
                        recorded.remove(crate::runtime::Attribute::Protected);
                        actual.remove(crate::runtime::Attribute::Protected);
                    }
                    actual != recorded
                }
                None => descriptor(name).is_some_and(|d| {
                    d.opcode.is_some()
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
    fn check_source(&self, s: &Session, source: &Expr) -> Result<(), EvalError> {
        if let Expr::Call { head, args } = source {
            if let Some(name) = expr_as_symbol(head) {
                self.check_head(s, name)?;
                // These specialized traversals consume an already compiled
                // literal Function, without issuing a separate Function block.
                if name.is_system() && matches!(name.name(), "Map" | "Scan" | "Fold") {
                    if let Some(Expr::Call { head, .. }) = args.first() {
                        if let Some(f) =
                            expr_as_symbol(head).filter(|f| f.is_system_name("Function"))
                        {
                            self.check_head(s, f)?;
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
                if s.vm_witness_admitted(name) || s.engine.extension_epoch(name).is_some() {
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

impl Block {
    #[inline]
    pub(in crate::runtime::vm) fn check_issue(
        &self,
        s: &Session,
        pc: usize,
    ) -> Result<(), EvalError> {
        if !self.guards.current(s) {
            self.check_selected(s, pc)?;
        }
        Ok(())
    }
    #[cold]
    fn check_selected(&self, s: &Session, pc: usize) -> Result<(), EvalError> {
        if let Some(root) = &self.root {
            self.guards.check_source(s, root)?;
        }
        for (start, end, expr) in &self.sources {
            if *start <= pc && pc < *end {
                self.guards.check_source(s, expr)?;
            }
        }
        Ok(())
    }
}
