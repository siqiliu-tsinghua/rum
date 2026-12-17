use super::*;
use std::collections::HashSet;

mod association_tail;

const ASSOCIATION_STABILITY_RECURSIVE_FRONT_DEPTH: usize = 16;

impl Session {
    pub(in crate::runtime) fn call_stability_uncached_with_bloom(
        &mut self,
        head: &SharedExpr,
        args: &SharedArgs,
    ) -> (bool, StabilityBloom) {
        let (head_stable, mut bloom) = self.cached_expr_stability_with_bloom(head);
        if !head_stable {
            return (false, bloom);
        }

        if let Some((stable, data_bloom)) =
            self.data_constructor_stability_with_bloom(head, args, bloom)
        {
            return (stable, data_bloom);
        }

        if self.call_head_has_evaluation_effect(head, args) {
            return (false, bloom);
        }

        if let Some(name) = expr_as_symbol(head) {
            if name.is_system_name(heads::structure::LIST)
                && args.iter().all(|arg| {
                    matches!(
                        arg,
                        Expr::Atom(Atom::Integer(_) | Atom::Rational(_) | Atom::String(_))
                    )
                })
            {
                return (true, bloom);
            }
        }

        for arg in args.iter() {
            let (arg_stable, arg_bloom) = self.cached_expr_stability_with_bloom(arg);
            bloom.union_assign(arg_bloom);
            if !arg_stable {
                return (false, bloom);
            }
        }

        (true, bloom)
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
        let mut indexed_keys: Option<HashSet<Expr>> = None;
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
                    let mut keys = HashSet::with_capacity(args.len());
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

            if self.symbol_call_args_have_no_evaluation_effect(symbol, args) {
                return false;
            }
            return self.symbol_call_head_has_evaluation_effect(symbol, args.is_empty());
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

    fn symbol_call_head_has_evaluation_effect(
        &mut self,
        symbol: &Symbol,
        args_empty: bool,
    ) -> bool {
        let key = SymbolCallEffectKey {
            symbol: symbol.clone(),
            args_empty,
        };
        if let Some(entry) = self.symbol_call_effect_cache.get(&key) {
            if entry.generation == self.symbol_cache_generation {
                return entry.has_effect;
            }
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

fn hold_literal_stability_with_bloom(
    args: &[Expr],
    mut bloom: StabilityBloom,
) -> (bool, StabilityBloom) {
    for symbol in crate::runtime::collect_upvalue_candidate_symbols(args) {
        bloom.union_assign(
            crate::runtime::evaluation_cache::stability::symbol_stability_bloom(&symbol),
        );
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
