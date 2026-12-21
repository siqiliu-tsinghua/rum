use super::*;
use crate::runtime::model::ExprSet;

mod association_tail;

const ASSOCIATION_STABILITY_RECURSIVE_FRONT_DEPTH: usize = 16;

impl Session {
    pub(in crate::runtime) fn call_stability_uncached_with_bloom(
        &mut self,
        head: &SharedExpr,
        args: &SharedArgs,
    ) -> (bool, StabilityBloom, Option<u32>) {
        let (head_stable, mut bloom) = self.cached_expr_stability_with_bloom(head);
        if !head_stable {
            return (false, bloom, None);
        }

        if let Some(name) = expr_as_symbol(head) {
            if name.is_system_name("Times") && name.identity().is_none() && args.len() >= 2 {
                if let Some(stable) = self.canonical_symbolic_times_stability(name, args, bloom) {
                    return (stable.0, stable.1, None);
                }
            }
        }

        if let Some((stable, data_bloom)) =
            self.data_constructor_stability_with_bloom(head, args, bloom)
        {
            return (stable, data_bloom, None);
        }

        if let Some(name) = expr_as_symbol(head) {
            if name.is_system_name(heads::structure::LIST) {
                if let Some(bytes) = CallStabilityCache::literal_list_payload_bytes(name, args) {
                    // No symbol can splice Nothing. We already know the
                    // complete payload, so admission need not scan it again.
                    return (
                        !self.symbol_call_has_evaluation_effect(name, args),
                        bloom,
                        Some(bytes),
                    );
                }
            }
        }

        if self.call_head_has_evaluation_effect(head, args) {
            return (false, bloom, None);
        }

        for arg in args.iter() {
            let (arg_stable, arg_bloom) = self.cached_expr_stability_with_bloom(arg);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom, None);
            }
        }

        (true, bloom, None)
    }

    pub(in crate::runtime) fn call_stability_uncached_with_bloom_association_rooted(
        &mut self,
        head: &SharedExpr,
        args: &SharedArgs,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let (head_stable, mut bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(head, remaining_depth);
        if !head_stable {
            return (false, bloom);
        }

        if let Some((stable, data_bloom)) = self
            .data_constructor_stability_with_bloom_association_rooted(
                head,
                args,
                bloom,
                remaining_depth,
            )
        {
            return (stable, data_bloom);
        }

        if self.call_head_has_evaluation_effect(head, args) {
            return (false, bloom);
        }

        for arg in args.iter() {
            let (arg_stable, arg_bloom) =
                self.association_rooted_cached_expr_stability_with_bloom(arg, remaining_depth);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom);
            }
        }

        (true, bloom)
    }

    /// Boolean-only fixed-point check for a canonical `Hold` call. Used by
    /// VM literal hosting on short-lived generated-symbol expressions, where
    /// call-cache insertion would only populate one-shot entries and the
    /// bloom is not needed because no verdict is cached.
    pub(in crate::runtime) fn hold_literal_fixed_point(&mut self, expr: &Expr) -> bool {
        let Expr::Call { head, args } = expr else {
            return false;
        };
        let Some(name) = expr_as_symbol(head) else {
            return false;
        };
        if !name.is_system_name("Hold") {
            return false;
        }
        self.symbol_is_atom_evaluation_stable(name)
            && !self.vm_hold_requires_dispatch(*name, args)
            && hold_all_literal_args_are_stable(args)
    }

    fn data_constructor_stability_with_bloom(
        &mut self,
        head: &Expr,
        args: &[Expr],
        bloom: StabilityBloom,
    ) -> Option<(bool, StabilityBloom)> {
        let symbol = expr_as_symbol(head)?;
        if !self.literal_data_eligible(symbol, args) {
            return None;
        }
        if matches!(symbol.name(), "Pattern" | "Blank") {
            if symbol.identity().is_some()
                || !self
                    .definitions
                    .get(symbol)
                    .is_none_or(|definition| definition.is_empty())
                || self.cached_attribute_set_for_symbol(symbol)
                    != crate::runtime::default_system_attribute_set(symbol)
            {
                return None;
            }
            return Some(if symbol.name() == "Pattern" {
                self.pattern_data_stability_with_bloom(args, bloom)
            } else {
                self.blank_data_stability_with_bloom(args, bloom)
            });
        }

        match symbol.name() {
            "Association" => Some(self.association_data_stability_with_bloom(args, bloom)),
            "Failure" => Some(self.failure_data_stability_with_bloom(args, bloom)),
            "Missing" | "Success" | "TerminatedEvaluation" => {
                Some(self.all_args_stability_with_bloom(args, bloom))
            }
            "HoldAllComplete" | "HoldComplete" => Some((true, bloom)),
            "Function" | "Hold" | "HoldAll" | "HoldPattern" => {
                Some(hold_literal_stability_with_bloom(args, bloom))
            }
            "Rule" => Some(self.rule_data_stability_with_bloom(args, bloom)),
            "RuleDelayed" => Some(self.rule_delayed_data_stability_with_bloom(args, bloom)),
            _ => None,
        }
    }

    fn data_constructor_stability_with_bloom_association_rooted(
        &mut self,
        head: &Expr,
        args: &[Expr],
        bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> Option<(bool, StabilityBloom)> {
        let symbol = expr_as_symbol(head)?;
        if !self.literal_data_eligible(symbol, args) {
            return None;
        }
        if matches!(symbol.name(), "Pattern" | "Blank") {
            if symbol.identity().is_some()
                || !self
                    .definitions
                    .get(symbol)
                    .is_none_or(|definition| definition.is_empty())
                || self.cached_attribute_set_for_symbol(symbol)
                    != crate::runtime::default_system_attribute_set(symbol)
            {
                return None;
            }
            return Some(if symbol.name() == "Pattern" {
                self.pattern_data_stability_with_bloom_association_rooted(
                    args,
                    bloom,
                    remaining_depth,
                )
            } else {
                self.blank_data_stability_with_bloom(args, bloom)
            });
        }

        match symbol.name() {
            "Association" => Some(
                self.association_data_stability_with_bloom_association_rooted(
                    args,
                    bloom,
                    remaining_depth,
                ),
            ),
            "Failure" => Some(self.failure_data_stability_with_bloom_association_rooted(
                args,
                bloom,
                remaining_depth,
            )),
            "Missing" | "Success" | "TerminatedEvaluation" => Some(
                self.all_args_stability_with_bloom_association_rooted(args, bloom, remaining_depth),
            ),
            "HoldAllComplete" | "HoldComplete" => Some((true, bloom)),
            "Function" | "Hold" | "HoldAll" | "HoldPattern" => {
                Some(hold_literal_stability_with_bloom(args, bloom))
            }
            "Rule" => Some(self.rule_data_stability_with_bloom_association_rooted(
                args,
                bloom,
                remaining_depth,
            )),
            "RuleDelayed" => Some(
                self.rule_delayed_data_stability_with_bloom_association_rooted(
                    args,
                    bloom,
                    remaining_depth,
                ),
            ),
            _ => None,
        }
    }

    #[inline(never)]
    fn all_args_stability_with_bloom(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        for arg in args {
            let (arg_stable, arg_bloom) = self.cached_expr_stability_with_bloom(arg);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom);
            }
        }

        (true, bloom)
    }

    #[inline(never)]
    fn all_args_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        for arg in args {
            let (arg_stable, arg_bloom) =
                self.association_rooted_cached_expr_stability_with_bloom(arg, remaining_depth);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom);
            }
        }

        (true, bloom)
    }

    #[cold]
    #[inline(never)]
    fn failure_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        let [_, details] = args else {
            return self.all_args_stability_with_bloom(args, bloom);
        };
        if failure_details_would_normalize(details) {
            return (false, bloom);
        }

        self.all_args_stability_with_bloom(args, bloom)
    }

    #[cold]
    #[inline(never)]
    fn failure_data_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let [_, details] = args else {
            return self.all_args_stability_with_bloom_association_rooted(
                args,
                bloom,
                remaining_depth,
            );
        };
        if failure_details_would_normalize(details) {
            return (false, bloom);
        }

        self.all_args_stability_with_bloom_association_rooted(args, bloom, remaining_depth)
    }

    #[inline(never)]
    fn association_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        self.association_data_stability_with_bloom_association_rooted(
            args,
            bloom,
            ASSOCIATION_STABILITY_RECURSIVE_FRONT_DEPTH,
        )
    }

    #[inline(never)]
    fn association_data_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let mut linear_keys: Vec<Expr> =
            Vec::with_capacity(args.len().min(ASSOCIATION_INDEX_THRESHOLD + 1));
        let mut indexed_keys: Option<ExprSet> = None;
        for arg in args {
            let Some(entry) = parse_association_entry_form(arg) else {
                return (false, bloom);
            };

            if let Some(keys) = indexed_keys.as_mut() {
                if !keys.insert(entry.key) {
                    return (false, bloom);
                }
            } else {
                if linear_keys.iter().any(|key| key == &entry.key) {
                    return (false, bloom);
                }
                linear_keys.push(entry.key);
                if linear_keys.len() > ASSOCIATION_INDEX_THRESHOLD {
                    let mut keys =
                        ExprSet::with_capacity_and_hasher(args.len(), Default::default());
                    keys.extend(linear_keys.drain(..));
                    indexed_keys = Some(keys);
                }
            }

            let (arg_stable, arg_bloom) =
                self.association_rooted_cached_expr_stability_with_bloom(arg, remaining_depth);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom);
            }
        }

        (true, bloom)
    }

    #[inline(never)]
    fn rule_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        let [lhs, rhs] = args else {
            return (false, bloom);
        };
        let (lhs_stable, lhs_bloom) = self.cached_expr_stability_with_bloom(lhs);
        bloom.union_assign(lhs_bloom);
        if !lhs_stable {
            return (false, bloom);
        }
        let (rhs_stable, rhs_bloom) = self.cached_expr_stability_with_bloom(rhs);
        bloom.union_assign(rhs_bloom);
        (rhs_stable, bloom)
    }

    #[inline(never)]
    fn rule_data_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let [lhs, rhs] = args else {
            return (false, bloom);
        };
        let (lhs_stable, lhs_bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(lhs, remaining_depth);
        bloom.union_assign(lhs_bloom);
        if !lhs_stable {
            return (false, bloom);
        }
        let (rhs_stable, rhs_bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(rhs, remaining_depth);
        bloom.union_assign(rhs_bloom);
        (rhs_stable, bloom)
    }

    #[inline(never)]
    fn rule_delayed_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        let [lhs, _rhs] = args else {
            return (false, bloom);
        };
        let (lhs_stable, lhs_bloom) = self.cached_expr_stability_with_bloom(lhs);
        bloom.union_assign(lhs_bloom);
        (lhs_stable, bloom)
    }

    #[inline(never)]
    fn rule_delayed_data_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let [lhs, _rhs] = args else {
            return (false, bloom);
        };
        let (lhs_stable, lhs_bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(lhs, remaining_depth);
        bloom.union_assign(lhs_bloom);
        (lhs_stable, bloom)
    }

    #[inline(never)]
    fn pattern_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        let [binding, body] = args else {
            return (false, bloom);
        };
        let Expr::Atom(Atom::Symbol(_)) = binding else {
            return (false, bloom);
        };
        let (binding_stable, binding_bloom) = self.cached_expr_stability_with_bloom(binding);
        bloom.union_assign(binding_bloom);
        if !binding_stable {
            return (false, bloom);
        }
        let (body_stable, body_bloom) = self.cached_expr_stability_with_bloom(body);
        bloom.union_assign(body_bloom);
        (body_stable, bloom)
    }

    #[inline(never)]
    fn pattern_data_stability_with_bloom_association_rooted(
        &mut self,
        args: &[Expr],
        mut bloom: StabilityBloom,
        remaining_depth: usize,
    ) -> (bool, StabilityBloom) {
        let [binding, body] = args else {
            return (false, bloom);
        };
        let Expr::Atom(Atom::Symbol(_)) = binding else {
            return (false, bloom);
        };
        let (binding_stable, binding_bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(binding, remaining_depth);
        bloom.union_assign(binding_bloom);
        if !binding_stable {
            return (false, bloom);
        }
        let (body_stable, body_bloom) =
            self.association_rooted_cached_expr_stability_with_bloom(body, remaining_depth);
        bloom.union_assign(body_bloom);
        (body_stable, bloom)
    }

    fn blank_data_stability_with_bloom(
        &mut self,
        args: &[Expr],
        bloom: StabilityBloom,
    ) -> (bool, StabilityBloom) {
        (args.is_empty(), bloom)
    }

    pub(in crate::runtime) fn symbol_is_atom_evaluation_stable(&mut self, symbol: &Symbol) -> bool {
        if self.has_dynamic_own_value_binding(symbol) {
            return false;
        }

        if let Some(entry) = self.stable_symbol_cache.get(symbol) {
            if entry.generation == self.symbol_cache_generation {
                return entry.stable;
            }
        }

        let stable = self.symbol_is_atom_evaluation_stable_uncached(symbol);
        self.stable_symbol_cache.insert(
            *symbol,
            SymbolStabilityCacheEntry {
                generation: self.symbol_cache_generation,
                stable,
            },
        );
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::StableSymbolCache,
        );
        stable
    }

    pub(in crate::runtime) fn symbol_is_atom_evaluation_stable_uncached(
        &self,
        symbol: &Symbol,
    ) -> bool {
        if symbol.context() == SYSTEM_CONTEXT
            && matches!(
                symbol.name(),
                "$Context"
                    | "$ContextPath"
                    | "$Packages"
                    | "$InputFileName"
                    | "$Path"
                    | "$MessageList"
            )
        {
            return false;
        }

        if self.declared_stubs.contains(symbol)
            && !self
                .loaded_packages
                .iter()
                .any(|loaded| loaded == symbol.context())
        {
            return false;
        }

        if self.removed_symbols.contains(symbol) {
            return false;
        }

        if self.has_dynamic_own_value_binding(symbol) {
            return false;
        }

        self.definitions.get(symbol).is_none_or(|definition| {
            definition.own_value.is_none()
                && definition.delayed_own_value.is_none()
                && definition.up_values.is_empty()
        })
    }

    /// A `Times` call whose arguments are already stable, strictly in
    /// canonical order, and outside the arithmetic reduction shapes evaluates
    /// to itself under the default catalog handler. Returns `None` whenever
    /// the proof does not apply so the ordinary effect and argument walk runs.
    fn canonical_symbolic_times_stability(
        &mut self,
        name: &Symbol,
        args: &[Expr],
        mut bloom: StabilityBloom,
    ) -> Option<(bool, StabilityBloom)> {
        if !self.evaluation_attributes_match_default(name)
            || self.definitions.get(name).is_some_and(|d| !d.is_empty())
            || !self.vm_catalog_builtin_is_canonical(*name)
            || self.live_upvalue_tag_in_arguments(args)
        {
            return None;
        }

        let mut previous: Option<&Expr> = None;
        for arg in args {
            if !symbolic_product_factor_is_quotable(arg) {
                return None;
            }
            let (stable, arg_bloom) = self.cached_expr_stability_with_bloom(arg);
            bloom.union_assign(arg_bloom);
            if !stable {
                return None;
            }
            if let Some(previous) = previous {
                if !compare_expr_canonical(previous, arg).is_lt() {
                    return None;
                }
            }
            previous = Some(arg);
        }
        Some((true, bloom))
    }

    fn evaluation_attributes_match_default(&mut self, name: &Symbol) -> bool {
        let mut live = self.cached_attribute_set_for_symbol(name);
        let mut default = crate::runtime::default_system_attribute_set(name);
        live.remove(Attribute::Protected);
        default.remove(Attribute::Protected);
        live == default
    }

    fn derivative_application_has_evaluation_effect(
        &mut self,
        base: Symbol,
        args: &[Expr],
    ) -> bool {
        !self.symbol_is_atom_evaluation_stable(&base)
            || !self.evaluation_attributes_match_default(&base)
            || self.definitions.get(&base).is_some_and(|d| !d.is_empty())
            || self.live_upvalue_tag_in_arguments(args)
    }

    fn live_upvalue_tag_in_arguments(&self, args: &[Expr]) -> bool {
        self.has_up_value_definitions
            && args
                .iter()
                .filter_map(crate::runtime::upvalue_tag_symbol_at_position)
                .any(|tag| {
                    self.definitions
                        .get(tag)
                        .is_some_and(|definition| !definition.up_values.is_empty())
                })
    }

    #[inline(never)]
    fn call_head_has_evaluation_effect(&mut self, head: &Expr, args: &[Expr]) -> bool {
        if let Some(symbol) = expr_as_symbol(head) {
            if symbol.is_system_name(heads::structure::LIST)
                && args.iter().any(|arg| {
                    matches!(
                        arg,
                        Expr::Atom(Atom::Symbol(name)) if name.is_system_name("Nothing")
                    )
                })
            {
                return true;
            }

            return self.symbol_call_has_evaluation_effect(symbol, args);
        }

        if let Some(base) = crate::runtime::base_head_symbol_of_nested_call(head) {
            if base.is_system_name("Derivative") && base.identity().is_none() {
                return self.derivative_application_has_evaluation_effect(*base, args);
            }
        }

        let attributes = self.cached_attribute_set_for_head(head);
        if attributes.contains(Attribute::Listable)
            || attributes.contains(Attribute::Orderless)
            || attributes.contains(Attribute::Flat)
        {
            return true;
        }

        if parse_function(head).is_some()
            || parse_composition(head).is_some()
            || is_failure_expr(head)
            || is_success_expr(head)
            || has_association_head(head)
            || is_callable_operator_wrapper(head)
            || is_callable_failsafe_wrapper(head)
        {
            return true;
        }

        true
    }

    fn symbol_call_args_have_no_evaluation_effect(
        &mut self,
        symbol: &Symbol,
        args: &[Expr],
    ) -> bool {
        if self.has_up_value_definitions
            || symbol.context() == SYSTEM_CONTEXT && symbol.name() == heads::patterns::DEFAULT
        {
            return false;
        }

        let attributes = self.cached_attribute_set_for_symbol(symbol);
        if attributes.contains(Attribute::Listable)
            || attributes.contains(Attribute::Orderless)
            || attributes.contains(Attribute::Flat)
            || !matches!(attributes.hold_attribute(), HoldAttribute::None)
        {
            return false;
        }

        if self
            .cached_builtin_dispatch_spec_for_symbol(symbol)
            .is_some()
        {
            return false;
        }

        let Some(definition) = self.definitions.get(symbol) else {
            return false;
        };
        if !definition.up_values.is_empty()
            || !definition.sub_values.is_empty()
            || definition.down_values.is_empty()
        {
            return false;
        }

        definition
            .down_value_shallow_signatures()
            .is_some_and(|signatures| {
                signatures
                    .iter()
                    .all(|signature| !signature.could_match_args(args))
            })
    }

    fn symbol_call_has_evaluation_effect(&mut self, symbol: &Symbol, args: &[Expr]) -> bool {
        let args_empty = args.is_empty();
        let key = SymbolCallEffectKey {
            symbol: symbol.clone(),
            args_empty,
        };
        if let Some(entry) = self.symbol_call_effect_cache.get(&key) {
            if entry.generation == self.symbol_cache_generation {
                // A cached inert head needs no further argument-specific
                // exclusion. An effectful head can still miss every rule.
                return entry.has_effect
                    && !self.symbol_call_args_have_no_evaluation_effect(symbol, args);
            }
        }
        if self.symbol_call_args_have_no_evaluation_effect(symbol, args) {
            return false;
        }

        let has_effect = self.symbol_call_head_has_evaluation_effect_uncached(symbol, args_empty);
        self.symbol_call_effect_cache.insert(
            key,
            CallEffectCacheEntry {
                generation: self.symbol_cache_generation,
                has_effect,
            },
        );
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::SymbolCallEffectCache,
        );
        has_effect
    }

    fn symbol_call_head_has_evaluation_effect_uncached(
        &mut self,
        symbol: &Symbol,
        args_empty: bool,
    ) -> bool {
        let attributes = self.cached_attribute_set_for_symbol(symbol);
        if attributes.contains(Attribute::Listable)
            || attributes.contains(Attribute::Orderless)
            || attributes.contains(Attribute::Flat)
        {
            return true;
        }

        if self
            .cached_builtin_dispatch_spec_for_symbol(symbol)
            .is_some()
        {
            return true;
        }

        self.definitions.get(symbol).is_some_and(|definition| {
            !definition.down_values.is_empty()
                || !definition.sub_values.is_empty()
                || (!args_empty && !definition.up_values.is_empty())
        })
    }

    /// A literal shortcut must not hide a live VM call in a returned
    /// expression (for example the wrapper constructed by Extract).
    #[inline(always)]
    fn literal_data_eligible(&self, symbol: &Symbol, args: &[Expr]) -> bool {
        if symbol.context() != SYSTEM_CONTEXT {
            return false;
        }
        if self.vm_hold_requires_dispatch(*symbol, args) {
            return false;
        }
        true
    }
}

fn symbolic_product_factor_is_quotable(expr: &Expr) -> bool {
    match expr {
        Expr::Atom(Atom::Symbol(_)) => true,
        Expr::Call { .. } => {
            crate::runtime::base_head_symbol_of_nested_call(expr).is_some_and(|base| {
                !base.is_system()
                    || (base.is_system_name("Derivative") && base.identity().is_none())
            })
        }
        _ => false,
    }
}

fn hold_literal_stability_with_bloom(
    args: &[Expr],
    mut bloom: StabilityBloom,
) -> (bool, StabilityBloom) {
    // Unlike matching, bloom union is insensitive to order and duplicates.
    for arg in args {
        if let Some(tag) = crate::runtime::upvalue_tag_symbol_at_position(arg) {
            bloom.union_assign(
                crate::runtime::evaluation_cache::stability::symbol_stability_bloom(tag),
            );
        }
    }
    (hold_all_literal_args_are_stable(args), bloom)
}

#[inline(never)]
fn hold_all_literal_args_are_stable(args: &[Expr]) -> bool {
    args.iter()
        .all(|arg| !is_direct_hold_escape_wrapper(arg) && sequence_items(arg).is_none())
}

fn is_direct_hold_escape_wrapper(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, args }
            if args.len() == 1
                && (is_system_symbol_name(head, "Evaluate")
                    || is_system_symbol_name(head, "Unevaluated"))
    )
}

#[cold]
#[inline(never)]
fn failure_details_would_normalize(expr: &Expr) -> bool {
    if association_entries_from_expr(expr).is_some() {
        return false;
    }

    if parse_association_entry_form(expr).is_some() {
        return true;
    }

    let Expr::Call { head, args } = expr else {
        return false;
    };
    is_system_symbol_name(head, heads::structure::LIST)
        && args.iter().all(immediate_rule_entry_expr)
}

fn immediate_rule_entry_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Call { head, args }
            if is_system_symbol_name(head, "Rule") && args.len() == 2
    )
}

#[cfg(test)]
mod hold;
