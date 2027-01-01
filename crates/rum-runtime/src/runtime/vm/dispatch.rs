//! Resolve calls against this session's installed catalog and downvalues.
use super::bytecode::{Parameter, UnaryPattern, unary_pattern};
use super::error;
use super::frames::{Code, Frame};
use super::machine::Machine;
use crate::runtime::vm::guest::BuildProof;
use crate::runtime::{
    BuiltinDispatch, BuiltinFn, BuiltinSpec, EvalError, RuleApplicationSource, Session,
    SymbolExprMap, substitute_rule_bindings_for_rhs,
};
use rum_core::{Atom, Expr, SharedArgs, Symbol};

pub(super) fn require_inert_tag(session: &Session, name: &Symbol) -> Result<(), EvalError> {
    // An arithmetic tag alone cannot rewrite a bare user symbol.
    if !session.vm_inert_arithmetic_tag(name) {
        return Err(error(&format!("unsupported symbol evaluation for {name}")));
    }
    Ok(())
}

impl Session {
    /// Static spelling and default attributes do not install a builtin. Even
    /// in a bare session its arguments still use those live attributes.
    pub(super) fn vm_unregistered_head(&self, name: &Symbol) -> bool {
        name.is_system()
            // An identity-bearing data constructor has no canonical ABI. Do
            // not relax the rejection of identity-distinct instructions.
            && (name.identity().is_none() || {
                let canonical = Symbol::system(name.name());
                super::routes::descriptor(&canonical).map_or_else(
                    || self.builtin_dispatch_spec_for_symbol(&canonical).is_none_or(|s| s.handler.is_none()),
                    |d| d.build,
                )
            })
            && self.builtin_dispatch_spec_for_symbol(name).is_none()
            && !self.removed_symbols.contains(name)
            && !self.declared_stubs.contains(name)
    }

    pub(super) fn vm_metadata_head(&self, name: Symbol) -> bool {
        self.engine.metadata_epoch(name).is_some()
            && self
                .builtin_dispatch_spec_for_symbol(&name)
                .is_some_and(|s| s.dispatch == BuiltinDispatch::None && s.handler.is_none())
    }

    /// The hold-literal shortcut depends on the original binding
    /// and an unchanged hold plan. Decline it on live VM work, including a
    /// replacement: the ordinary stability test then sees the installed ABI.
    #[inline]
    pub(in crate::runtime) fn vm_hold_requires_dispatch(
        &self,
        name: Symbol,
        args: &[Expr],
    ) -> bool {
        matches!(
            name.name(),
            "Function" | "Hold" | "HoldAll" | "HoldPattern" | "HoldAllComplete" | "HoldComplete"
        ) && self.vm_live_hold(name, args)
    }

    #[inline(never)]
    fn vm_live_hold(&self, name: Symbol, args: &[Expr]) -> bool {
        let spec = self.builtin_dispatch_spec_for_symbol(&name);
        self.engine.state(super::routes::descriptor(&name), spec) != super::routes::State::Canonical
            || self.definitions.contains_key(&name)
            || spec.is_some_and(|spec| {
                self.attribute_set_for_symbol(&name) != spec.attributes
                    || !self.capability_policy.allows(spec.capability)
                    || self.has_up_value_definitions
                        && !spec
                            .attributes
                            .contains(crate::runtime::Attribute::HoldAllComplete)
                        && args.iter().any(|arg| {
                            crate::runtime::upvalue_tag_symbol_at_position(arg)
                                .and_then(|symbol| self.definitions.get(symbol))
                                .is_some_and(|d| !d.up_values.is_empty())
                        })
            })
    }

    /// Only System calls with a real Build path can use its definition
    /// scan. A new handler on a reserved name cannot borrow this admission.
    pub(super) fn vm_build_target(&self, name: Symbol) -> bool {
        name.is_system()
            && (super::routes::descriptor(&name)
                .map_or_else(|| self.vm_unregistered_head(&name), |d| d.build)
                || self.vm_metadata_head(name))
            && self.vm_build_spec(name).is_ok()
    }

    /// No handler is needed for guest data or for metadata. Native and leaf
    /// owners are installation-attested; the kernel wrappers must additionally
    /// be the actual core literal/escape specs. A merged fallback is neither.
    pub(super) fn vm_build_spec(
        &self,
        name: Symbol,
    ) -> Result<Option<(BuiltinSpec, super::routes::Owner)>, EvalError> {
        use super::routes::{Owner, State, descriptor};
        if !name.is_system() && super::guest::supported_user_attributes(self, &name) {
            return Ok(None);
        }
        let route = descriptor(&name);
        let spec = self.builtin_dispatch_spec_for_symbol(&name);
        match self.engine.state(route, spec) {
            State::Absent | State::Structural if self.vm_unregistered_head(&name) => Ok(None),
            State::Structural if route.is_some_and(|d| d.build) => Ok(None),
            State::Canonical
                if spec.is_some_and(|s| s.dispatch == BuiltinDispatch::Ordinary)
                    && route.is_some_and(|d| {
                        d.primitive()
                            || (d.build || d.opcode == Some("Function"))
                                && (matches!(d.owner, Owner::Native | Owner::Leaf | Owner::Library)
                                    || spec
                                        == crate::runtime::default_builtin_dispatch_spec_for_symbol(
                                            &name,
                                        ))
                    }) =>
            {
                Ok(spec.zip(route).map(|(spec, route)| (spec, route.owner)))
            }
            _ if self.vm_metadata_head(name) => Ok(None),
            _ => Err(error(&format!("invalid structural VM binding for {name}"))),
        }
    }

    pub(in crate::runtime) fn vm_inert_arithmetic_tag(&self, name: &Symbol) -> bool {
        !name.is_system()
            && !self.removed_symbols.contains(name)
            && !self.declared_stubs.contains(name)
            && self.dynamic_own_value_binding(name).is_none()
            && self.definitions.get(name).is_some_and(|d| {
                !d.up_values.is_empty() && d.own_value.is_none() && d.delayed_own_value.is_none()
            })
    }
}

impl Machine {
    pub(super) fn call_unary(
        &mut self,
        session: &mut Session,
        name: Symbol,
        arg: Expr,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        if !session.symbol_is_atom_evaluation_stable(&name) {
            if session.vm_loads_stub(&name) || super::guest::has_own_guards(session, name) {
                return self.apply_package_stub(session, name, vec![arg]);
            }
            if let Some(head) = super::guest::own_value(session, name)? {
                return self.apply_named_value(session, name, head, vec![arg]);
            }
            require_inert_tag(session, &name)?;
        }
        self.call_resolved_unary(session, name, arg, profile)
    }

    pub(super) fn call_resolved_unary(
        &mut self,
        session: &mut Session,
        name: Symbol,
        arg: Expr,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        let attrs = session.attribute_set_for_symbol(&name);
        // A single source operand can produce zero or more arguments.
        // Splice before normalization, even on an attributed guest head.
        if !attrs.sequence_hold()
            && matches!(&arg,Expr::Call { head,.. } if crate::runtime::is_system_symbol_name(head,"Sequence"))
        {
            return self.general_call(
                session,
                name,
                super::guest::user_arguments(vec![arg]),
                profile,
            );
        }
        if !attrs.is_empty() {
            return self.general_call(session, name, vec![arg].into(), profile);
        }
        let unobserved = super::guest::unobserved(&self.program, session);
        if session.has_up_value_definitions
            && !(unobserved
                && crate::runtime::expr_is_self_evaluating_atom(&arg)
                && session
                    .definitions
                    .get(&name)
                    .is_some_and(|d| d.up_values.is_empty() && !d.down_values.is_empty()))
        {
            return self.general_call(session, name, vec![arg].into(), profile);
        }
        if unobserved
            && crate::runtime::expr_is_self_evaluating_atom(&arg)
            && self.try_guarded_unary_rules(session, name, &arg)?
        {
            return Ok(());
        }
        // A non-compact rule continues this same stage on the scan cursor
        // at the same depth. A terminal miss below has no continuation.
        let mut turn = self.child_profile(profile);
        if let Some(p) = &mut turn {
            p.compact_down(session, name);
        }
        if let Some(def) = session.definitions.get(&name) {
            for (index, rule) in def.down_values.iter().enumerate() {
                if !rule.guards.is_empty() {
                    return self.general_call(session, name, vec![arg].into(), profile);
                }
                let Ok(pattern) = unary_pattern(&rule.lhs) else {
                    return self.general_call(session, name, vec![arg].into(), profile);
                };
                let parameter = match pattern {
                    UnaryPattern::Literal(literal) => {
                        if !rule.delayed && !unobserved {
                            return self.general_call(session, name, vec![arg].into(), profile);
                        }
                        if literal != &arg {
                            if let Some(p) = &mut turn {
                                p.fast_outcome(name, false);
                            }
                            continue;
                        }
                        None
                    }
                    UnaryPattern::Blank {
                        name: parameter_name,
                        constraint,
                    } => {
                        if !rule.delayed {
                            return self.general_call(session, name, vec![arg].into(), profile);
                        }
                        if let Some(constraint) = constraint {
                            if !unobserved || !crate::runtime::expr_is_self_evaluating_atom(&arg) {
                                return self.general_call(session, name, vec![arg].into(), profile);
                            }
                            if !crate::runtime::matcher_and_symbols::match_blank(
                                Some(constraint),
                                &arg,
                            ) {
                                if let Some(p) = &mut turn {
                                    p.fast_outcome(name, false);
                                }
                                continue;
                            }
                        }
                        Some(Parameter::Named(parameter_name))
                    }
                };
                if unobserved && crate::runtime::expr_is_self_evaluating_atom(&rule.rhs) {
                    self.values.push(rule.rhs.clone());
                    return Ok(());
                }
                let id = self
                    .program
                    .definition(session, &rule.lhs, &rule.rhs, parameter)?;
                // The general definition path shares the freshly renamed
                // RHS between the trace, the value and later applications.
                if self.program.definitions[id].instantiate {
                    return self.general_call(session, name, vec![arg].into(), profile);
                }
                let block = self.program.definitions[id].body;
                if let Some(p) = &mut turn {
                    p.fast_outcome(name, true);
                    p.compact_rhs(session, RuleApplicationSource::DownValue, name, index);
                }
                self.active_evaluations.enter_unary(
                    self.frames.len() + 1,
                    session.evaluation_epoch,
                    name,
                    &arg,
                )?;
                let source = if self.program.tracing {
                    let mut bindings = SymbolExprMap::default();
                    if let Some(Parameter::Named(symbol)) = parameter {
                        bindings.insert(symbol, arg.clone());
                    }
                    let _source = turn
                        .as_ref()
                        .map(|_| crate::runtime::profiling::expression_rebuild_source_symbol(name));
                    let rhs = substitute_rule_bindings_for_rhs(
                        &rule.rhs,
                        &bindings,
                        rule.rhs_may_splice_without_bindings,
                    );
                    let lhs = rule.lhs.clone();
                    let input = Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg.clone()]);
                    session.push_rule_applied_trace(
                        RuleApplicationSource::DownValue,
                        &input,
                        &lhs,
                        &rhs,
                    );
                    Some(rhs)
                } else {
                    None
                };
                let locals = if parameter.is_some() {
                    vec![arg]
                } else {
                    Vec::new()
                };
                let mut code = Code::new(block, self.values.len(), locals, source);
                code.catch_return = true;
                self.push_frame(Frame::Code(code));
                return Ok(());
            }
        }
        if let Some(mut p) = turn {
            p.miss();
        }
        self.values
            .push(Expr::call(Expr::Atom(Atom::Symbol(name)), vec![arg]));
        Ok(())
    }

    fn literal_comparison_guard(
        session: &mut Session,
        expr: &Expr,
    ) -> Result<Option<bool>, EvalError> {
        let Expr::Call { head, args } = expr else {
            return Ok(None);
        };
        let Some(name) = crate::runtime::expr_as_symbol(head).copied() else {
            return Ok(None);
        };
        if !name.is_system()
            || name.identity().is_some()
            || !matches!(
                name.name(),
                "Greater" | "Less" | "GreaterEqual" | "LessEqual" | "Equal" | "Unequal"
            )
        {
            return Ok(None);
        }
        let Some(value) = Self::literal_numeric_call(session, name, args)? else {
            return Ok(None);
        };
        Ok(Some(crate::runtime::is_system_symbol_name(&value, "True")))
    }

    /// Unobserved unary atom calls whose first downvalue rule is guarded:
    /// match rules in order, evaluate literal comparison guards directly, and
    /// apply the first surviving rule without a reconstruction turn. Any
    /// non-comparison guard, broader pattern or compile fallback
    /// declines untouched to the ordinary compact/general path.
    fn try_guarded_unary_rules(
        &mut self,
        session: &mut Session,
        name: Symbol,
        arg: &Expr,
    ) -> Result<bool, EvalError> {
        let rule_count = match session.definitions.get(&name) {
            Some(definition)
                if definition
                    .down_values
                    .first()
                    .is_some_and(|rule| !rule.guards.is_empty()) =>
            {
                definition.down_values.len()
            }
            _ => return Ok(false),
        };
        for index in 0..rule_count {
            let parameter;
            let guard_count;
            {
                let Some(rule) = session
                    .definitions
                    .get(&name)
                    .and_then(|definition| definition.down_values.get(index))
                else {
                    return Ok(false);
                };
                let Ok(pattern) = unary_pattern(&rule.lhs) else {
                    return Ok(false);
                };
                let pattern_parameter = match pattern {
                    UnaryPattern::Literal(literal) => {
                        if literal != arg {
                            continue;
                        }
                        None
                    }
                    UnaryPattern::Blank {
                        name: parameter_name,
                        constraint,
                    } => {
                        if !rule.delayed {
                            return Ok(false);
                        }
                        if let Some(constraint) = constraint {
                            if !crate::runtime::matcher_and_symbols::match_blank(
                                Some(constraint),
                                arg,
                            ) {
                                continue;
                            }
                        }
                        Some(parameter_name)
                    }
                };
                parameter = pattern_parameter;
                guard_count = rule.guards.len();
            }
            if guard_count != 0 {
                let mut bindings = SymbolExprMap::with_capacity_and_hasher(1, Default::default());
                if let Some(parameter) = parameter {
                    if !crate::runtime::bind_pattern_name(&parameter, arg.clone(), &mut bindings) {
                        return Ok(false);
                    }
                }
                let mut passed = true;
                for guard_index in 0..guard_count {
                    let guard = {
                        let Some(rule) = session
                            .definitions
                            .get(&name)
                            .and_then(|definition| definition.down_values.get(index))
                        else {
                            return Ok(false);
                        };
                        let Some(guard) = rule.guards.get(guard_index) else {
                            return Ok(false);
                        };
                        guard.clone()
                    };
                    let substituted = crate::runtime::substitute_bindings(&guard, &bindings);
                    match Self::literal_comparison_guard(session, &substituted)? {
                        Some(true) => {}
                        Some(false) => {
                            passed = false;
                            break;
                        }
                        None => return Ok(false),
                    }
                }
                if !passed {
                    continue;
                }
            }
            let body = {
                let Some(rule) = session
                    .definitions
                    .get(&name)
                    .and_then(|definition| definition.down_values.get(index))
                else {
                    return Ok(false);
                };
                if crate::runtime::expr_is_self_evaluating_atom(&rule.rhs) {
                    self.values.push(rule.rhs.clone());
                    return Ok(true);
                }
                if let (Some(parameter), Expr::Atom(Atom::Symbol(symbol))) = (parameter, &rule.rhs)
                {
                    if symbol == &parameter {
                        self.values.push(arg.clone());
                        return Ok(true);
                    }
                }
                let id = self.program.definition(
                    session,
                    &rule.lhs,
                    &rule.rhs,
                    parameter.map(Parameter::Named),
                )?;
                if self.program.definitions[id].instantiate {
                    return Ok(false);
                }
                self.program.definitions[id].body
            };
            self.active_evaluations.enter_unary(
                self.frames.len() + 1,
                session.evaluation_epoch,
                name,
                arg,
            )?;
            let locals = if parameter.is_some() {
                vec![arg.clone()]
            } else {
                Vec::new()
            };
            let mut code = Code::new(body, self.values.len(), locals, None);
            code.catch_return = true;
            self.push_frame(Frame::Code(code));
            return Ok(true);
        }
        self.values.push(Expr::call(
            Expr::Atom(Atom::Symbol(name)),
            vec![arg.clone()],
        ));
        Ok(true)
    }

    pub(super) fn general_call(
        &mut self,
        session: &mut Session,
        name: Symbol,
        args: SharedArgs,
        profile: &mut crate::runtime::vm::profile::Active,
    ) -> Result<(), EvalError> {
        let attrs = session.attribute_set_for_symbol(&name);
        let head = Expr::Atom(Atom::Symbol(name));
        let args = if attrs.is_empty() {
            args
        } else {
            if !super::guest::supported_user_attributes(session, &name) {
                return Err(error("unsupported attributes on user call"));
            }
            let args = session.normalize_call_args_shared(&head, args, attrs);
            match self.listable(session, &head, &args, attrs, profile)? {
                crate::runtime::ThreadingDispatch::Threaded(call) => {
                    return self.push_expression(session, call, false);
                }
                crate::runtime::ThreadingDispatch::Mismatch => {
                    self.values.push(Expr::call_with_shared_args(head, args));
                    return Ok(());
                }
                crate::runtime::ThreadingDispatch::NotApplicable => (),
            }
            args
        };
        if self.scoped_options_call(session, name, &args, profile)? {
            return Ok(());
        }
        if session.has_up_value_definitions
            || session
                .definitions
                .get(&name)
                .is_some_and(|d| !d.down_values.is_empty())
        {
            self.scan_definitions(session, head, args)?;
        } else {
            self.values.push(Expr::call_with_shared_args(head, args));
        }
        Ok(())
    }

    pub(super) fn scan_definitions(
        &mut self,
        s: &mut Session,
        head: Expr,
        args: SharedArgs,
    ) -> Result<(), EvalError> {
        self.scan_prepared(s, head, args, None)
    }

    pub(super) fn scan_prepared(
        &mut self,
        s: &mut Session,
        head: Expr,
        args: SharedArgs,
        build: Option<(Symbol, Option<SharedArgs>)>,
    ) -> Result<(), EvalError> {
        let cursor = self.definition_cursor(s, head, args, build)?;
        self.push_frame(Frame::Reconstruct(cursor));
        Ok(())
    }

    pub(super) fn definition_cursor(
        &mut self,
        s: &mut Session,
        head: Expr,
        args: SharedArgs,
        build: Option<(Symbol, Option<SharedArgs>)>,
    ) -> Result<Box<super::reconstruct::Reconstruction>, EvalError> {
        self.active_evaluations.enter(
            self.frames.len() + 1,
            s.evaluation_epoch,
            Expr::call_with_shared_args(head.clone(), args.clone()),
        )?;
        Ok(Box::new(super::reconstruct::Reconstruction::definitions(
            s,
            head,
            args,
            self.values.len(),
            build,
        )))
    }
}

/// Sandbox denial produces a guest value. Unsupported dispatch is a VM error.
pub(in crate::runtime) fn admitted(
    session: &mut Session,
    name: &str,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    admitted_symbol(session, Symbol::system(name))
}

pub(super) fn admitted_symbol(
    session: &mut Session,
    symbol: Symbol,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    admit_route(session, symbol, false)
}

/// The canonical ordinary handler when no definition, attribute change,
/// route replacement, capability refusal or effect trial would redirect it.
pub(super) fn canonical_eager_handler(session: &Session, symbol: Symbol) -> Option<BuiltinFn> {
    if session
        .definitions
        .get(&symbol)
        .is_some_and(|d| !d.is_empty())
    {
        return None;
    }
    let spec = session.builtin_dispatch_spec_for_symbol(&symbol)?;
    let handler = spec.handler?;
    let desc = super::routes::descriptor(&symbol);
    if spec.dispatch != BuiltinDispatch::Ordinary
        || session.engine.state(desc, Some(spec)) != super::routes::State::Canonical
        || !attributes_match(session, symbol, desc, spec)
        || !session.capability_policy.allows(spec.capability)
        || session.value_q_refuses_capability(spec.capability)
    {
        return None;
    }
    Some(handler)
}

pub(super) fn admit_route(
    session: &mut Session,
    symbol: Symbol,
    fixture_abi: bool,
) -> Result<Result<BuiltinFn, Expr>, EvalError> {
    let name = symbol.name();
    if session
        .definitions
        .get(&symbol)
        .is_some_and(|d| !d.is_empty())
    {
        return Err(error(&format!("unsupported definitions on {name}")));
    }
    let spec = session
        .builtin_dispatch_spec_for_symbol(&symbol)
        .ok_or_else(|| error(&format!("builtin {name} is not installed")))?;
    let handler = spec
        .handler
        .ok_or_else(|| error(&format!("builtin {name} has no handler")))?;
    let desc = super::routes::descriptor(&symbol);
    if !(session.engine.state(desc, Some(spec)) == super::routes::State::Canonical || fixture_abi)
        || !attributes_match(session, symbol, desc, spec)
    {
        return Err(error(&format!(
            "unsupported handler or attributes for {name}"
        )));
    }
    // During a ValueQ trial a refused effect is a failed trial. Returning
    // $Failed instead would turn the unchanged target into a positive hit.
    if session.value_q_refuses_capability(spec.capability)
        && !session.capability_policy.allows(spec.capability)
    {
        return Err(EvalError::Cancelled);
    }
    Ok(session
        .ensure_capability_allowed(name, spec.capability)
        .map(|()| handler))
}

// Keep this predicate in the caller. A codegen-unit split otherwise leaves it
// as a call on ordinary dispatch and regresses the default-path benchmarks.
#[inline(always)]
pub(super) fn attributes_match(
    session: &Session,
    symbol: Symbol,
    desc: Option<super::routes::Descriptor>,
    spec: crate::runtime::BuiltinSpec,
) -> bool {
    let mut attributes = if spec.attributes.is_empty() {
        crate::runtime::default_system_attribute_set(&symbol)
    } else {
        spec.attributes
    };
    let mut actual = session.attribute_set_for_symbol(&symbol);
    // Write protection changes neither operand modes nor the callable ABI.
    if actual != attributes && desc.is_some_and(|d| d.ignores_protection()) {
        actual.remove(crate::runtime::Attribute::Protected);
        attributes.remove(crate::runtime::Attribute::Protected);
    }
    actual == attributes
}

impl Session {
    /// Only an explicit registration has this ABI. The catalog admission
    /// routine above remains closed to replacements, including at implicit
    /// instruction sites such as the scalar Increment store.
    pub(super) fn extension_spec(
        &self,
        name: Symbol,
        binding: u64,
    ) -> Result<BuiltinSpec, EvalError> {
        if self.engine.extension_epoch(name) != Some(binding) {
            return Err(error(&format!("stale VM binding for {name}")));
        }
        self.builtin_dispatch_spec_for_symbol(&name)
            .filter(|spec| spec.handler.is_some() && spec.dispatch != BuiltinDispatch::None)
            .ok_or_else(|| error(&format!("invalid VM registration for {name}")))
    }
}

impl Machine {
    pub(super) fn extension(
        &mut self,
        s: &mut Session,
        name: Symbol,
        args: SharedArgs,
        binding: u64,
        enclosing: usize,
        profile: &mut super::profile::Active,
    ) -> Result<(), EvalError> {
        let spec = s.extension_spec(name, binding)?;
        if spec.dispatch == BuiltinDispatch::Ordinary {
            let head = Expr::Atom(Atom::Symbol(name));
            let attrs = s.attribute_set_for_symbol(&name);
            match self.listable(s, &head, &args, attrs, profile)? {
                crate::runtime::ThreadingDispatch::Threaded(call) => {
                    return self.push_expression(s, call, false);
                }
                crate::runtime::ThreadingDispatch::Mismatch => {
                    self.values.push(Expr::call_with_shared_args(head, args));
                    return Ok(());
                }
                crate::runtime::ThreadingDispatch::NotApplicable => (),
            }
            if s.has_up_value_definitions
                && !attrs.contains(crate::runtime::Attribute::HoldAllComplete)
            {
                if let Some(body) =
                    super::guest::upvalue(s, &head, &args, self.child_profile(profile))?
                {
                    return self.push_rule_rhs(s, body);
                }
            }
            if s.definitions.get(&name).is_some_and(|d| !d.is_empty()) {
                return Err(error(&format!("unsupported definitions on {name}")));
            }
        }
        if s.value_q_refuses_capability(spec.capability)
            && !s.capability_policy.allows(spec.capability)
        {
            return Err(EvalError::Cancelled);
        }
        if let Err(denied) = s.ensure_capability_allowed(spec.name, spec.capability) {
            self.values.push(denied);
            return Ok(());
        }
        let handler = spec
            .handler
            .ok_or_else(|| error("missing extension handler"))?;
        if self.program.profile.is_some() {
            profile.admitted(s, self.frames.len(), name, args.len(), false);
        }
        self.native_call(
            s,
            name,
            super::machine::native::Binding::Extension(binding),
            handler,
            args,
            enclosing,
        )
    }
}

impl Session {
    /// Enter this already-admitted native ABI. Neither subscribing to the
    /// event nor having a registered handler is admission.
    pub(in crate::runtime::vm) fn invoke_vm_handler(
        &mut self,
        handler: BuiltinFn,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        if crate::runtime::profiling::lexical_profile_enabled() {
            return self.profile_leaf(handler, name, args);
        }
        self.invoke_vm_body(handler, name, args)
    }

    pub(in crate::runtime::vm) fn invoke_vm_body(
        &mut self,
        handler: BuiltinFn,
        name: Symbol,
        args: &SharedArgs,
    ) -> Result<Expr, EvalError> {
        #[cfg(test)]
        self.vm_issue_event(name, super::oracle::Event::NativeHandler)?;
        let sink = self.interrupt_armed
            && self.print_sink.is_some()
            && name.is_system_name("Print")
            && !self.abandonment_active
            && !self.active_accepted_request_is_cancelled();
        let result = self.run_builtin_handler(handler, &Expr::Atom(Atom::Symbol(name)), args);
        if sink && self.active_accepted_request_is_cancelled() {
            self.engine.output_cancelled();
        }
        result
    }

    // A fresh Build has the same event and Print cancellation boundary as
    // invoke_vm_body. Keep the witness out of the general native ABI.
    pub(in crate::runtime::vm) fn invoke_build_body(
        &mut self,
        handler: BuiltinFn,
        name: Symbol,
        args: &SharedArgs,
        proof: BuildProof,
    ) -> Result<Expr, EvalError> {
        #[cfg(test)]
        self.vm_issue_event(name, super::oracle::Event::NativeHandler)?;
        let sink = self.interrupt_armed
            && self.print_sink.is_some()
            && name.is_system_name("Print")
            && !self.abandonment_active
            && !self.active_accepted_request_is_cancelled();
        let result = self.run_build_handler(handler, &Expr::Atom(Atom::Symbol(name)), args, proof);
        if sink && self.active_accepted_request_is_cancelled() {
            self.engine.output_cancelled();
        }
        result
    }

    fn run_build_handler(
        &mut self,
        handler: BuiltinFn,
        head: &Expr,
        args: &SharedArgs,
        proof: BuildProof,
    ) -> Result<Expr, EvalError> {
        observe_growth!(let _call = enter_handler(self, head));
        if self.current_memory_limit.is_some() {
            return self.run_accounting_build(handler, head, args, proof);
        }
        handler(self, head, args)
    }
}

pub(super) fn dispatch(
    session: &mut Session,
    symbol: Symbol,
    args: SharedArgs,
) -> Result<Expr, EvalError> {
    match admitted_symbol(session, symbol)? {
        Ok(handler) => session.invoke_vm_handler(handler, symbol, &args),
        Err(denied) => Ok(denied),
    }
}
