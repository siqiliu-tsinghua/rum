mod match_normalization;

use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;

impl Session {
    /// Lowers parsed syntax using the session's current context resolution.
    pub fn lower_syntax_expr(&self, syntax: &SyntaxExpr) -> Result<Expr, EvalError> {
        lower_syntax_expr_with(syntax, &mut |raw| self.resolve_symbol_name(raw, true))
    }

    pub(super) fn builtin_spec_for_symbol(&self, symbol: &Symbol) -> Option<&BuiltinSpec> {
        symbol
            .is_system()
            .then(|| self.builtins.get(symbol))
            .flatten()
    }

    pub(super) fn builtin_dispatch_spec_for_symbol(&self, symbol: &Symbol) -> Option<BuiltinSpec> {
        if !symbol.is_system() {
            return None;
        }

        self.builtin_spec_for_symbol(symbol).copied()
    }

    pub(super) fn cached_builtin_dispatch_spec_for_symbol(
        &mut self,
        symbol: &Symbol,
    ) -> Option<BuiltinSpec> {
        if let Some(spec) = self.builtin_dispatch_spec_cache.get(symbol).copied() {
            return spec;
        }

        let spec = self.builtin_dispatch_spec_for_symbol(symbol);
        self.builtin_dispatch_spec_cache
            .insert(symbol.clone(), spec);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::BuiltinDispatchSpecCache,
        );
        spec
    }

    /// Resolves a symbol name through the active context path.
    pub fn resolve_symbol_name(&self, raw: &str, create_if_missing: bool) -> Option<Symbol> {
        if let Some((context, name)) = split_symbol_name(raw) {
            let context = normalize_context_name(context);
            return Some(self.active_symbol_for_name(&context, name));
        }

        let mut seen_contexts = BTreeSet::new();

        for context in self
            .context_path
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(self.current_context.as_str()))
        {
            if !seen_contexts.insert(context) {
                continue;
            }

            let symbol = self.active_symbol_for_name(context, raw);

            if self.symbol_exists(&symbol) {
                return Some(symbol);
            }
        }

        create_if_missing.then(|| self.active_symbol_for_name(&self.current_context, raw))
    }

    pub(super) fn active_symbol_for_name(&self, context: &str, name: &str) -> Symbol {
        if context == SYSTEM_CONTEXT {
            return Symbol::system(name);
        }

        self.symbol_generations
            .get(&symbol_generation_key(context, name))
            .copied()
            .map(|identity| Symbol::with_identity(context, name, identity))
            .unwrap_or_else(|| Symbol::new(context, name))
    }

    pub(super) fn symbol_exists(&self, symbol: &Symbol) -> bool {
        self.definitions.contains_key(symbol)
            || self.declared_stubs.contains(symbol)
            || self
                .attributes
                .get(symbol)
                .copied()
                .is_some_and(|attributes| !attributes.is_empty())
            || self
                .options
                .get(symbol)
                .is_some_and(|options| !options.is_empty())
            || self.syntax_information.contains_key(symbol)
            || self.message_symbol_counts.contains_key(symbol)
            || self.builtin_spec_for_symbol(symbol).is_some()
            || is_known_system_symbol(symbol)
    }

    pub(super) fn discount_message_symbol(&mut self, symbol: &Symbol) {
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::MessageDefinitions,
        );
        if let Some(count) = self.message_symbol_counts.get_mut(symbol) {
            *count -= 1;
            if *count == 0 {
                self.message_symbol_counts.remove(symbol);
                self.refresh_memory_owner(
                    crate::runtime::debug_tools::resources::MemoryOwner::MessageSymbolCounts,
                );
            }
        }
    }

    pub(super) fn rebuild_message_symbol_counts(&mut self) {
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::MessageDefinitions,
        );
        self.message_symbol_counts.clear();
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::MessageSymbolCounts,
        );
        let mut counts = std::mem::take(&mut self.message_symbol_counts);
        for key in self.message_definitions.keys() {
            *counts.entry(key.symbol).or_insert(0) += 1;
        }
        self.message_symbol_counts = counts;
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::MessageSymbolCounts,
        );
    }

    pub(super) fn attribute_set_for_symbol(&self, symbol: &Symbol) -> AttributeSet {
        self.attributes
            .get(symbol)
            .copied()
            .unwrap_or_else(|| default_system_attribute_set(symbol))
    }

    pub(super) fn cached_attribute_set_for_symbol(&mut self, symbol: &Symbol) -> AttributeSet {
        if let Some(attributes) = self.attribute_set_cache.get(symbol).copied() {
            return attributes;
        }

        let attributes = self.attribute_set_for_symbol(symbol);
        self.attribute_set_cache.insert(symbol.clone(), attributes);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::AttributeSetCache,
        );
        attributes
    }

    pub(super) fn set_attribute_set_for_symbol(
        &mut self,
        symbol: Symbol,
        attributes: AttributeSet,
    ) {
        let previous = self.attribute_set_for_symbol(&symbol);
        if previous == attributes {
            return;
        }

        self.bump_attribute_revision();
        let default = default_system_attribute_set(&symbol);

        if attributes == default {
            self.attributes.remove(&symbol);
        } else {
            self.attributes.insert(symbol, attributes);
        }
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::Attributes);
    }

    // Keep cold invalidation coupled to regular epoch diagnostics and
    // cache eviction without exporting the evaluator's internal call target.
    #[cold]
    #[inline(never)]
    pub(super) fn invalidate_stage_epoch(&mut self) {
        self.bump_evaluation_epoch();
    }

    pub(super) fn bump_attribute_revision(&mut self) {
        self.invalidate_attribute_sets();
        self.bump_evaluation_epoch();
    }

    #[inline]
    pub(super) fn invalidate_attribute_sets(&mut self) {
        self.attribute_revision = self.attribute_revision.saturating_add(1);
        self.attribute_set_cache.clear();
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::Attributes);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::AttributeSetCache,
        );
    }

    pub(super) fn resolve_load_target(&self, spec: &str) -> Result<PathBuf, EvalError> {
        self.find_load_target(spec)
            .map(|(path, _)| path)
            .ok_or_else(|| {
                let (_, searched) = self.load_target_candidates(spec);
                EvalError::LoadPathNotFound {
                    target: spec.to_string(),
                    searched,
                }
            })
    }

    pub(super) fn load_search_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();

        if let Some(parent) = self
            .load_stack
            .last()
            .and_then(|path| path.parent().map(Path::to_path_buf))
        {
            roots.push(parent);
        }

        roots.extend(self.package_search_paths.iter().cloned());
        dedup_paths(roots)
    }

    pub(super) fn find_load_target(&self, spec: &str) -> Option<(PathBuf, Vec<String>)> {
        let (candidates, searched) = self.load_target_candidates(spec);
        let file_io = self.file_io()?;

        for candidate in candidates {
            let probe = file_io.probe(&candidate);
            if probe.is_file {
                let path = probe
                    .resolved_path
                    .unwrap_or_else(|| normalize_found_path(&candidate));
                return Some((strip_windows_verbatim_prefix(path), searched));
            }
        }

        None
    }

    pub(super) fn load_target_candidates(&self, spec: &str) -> (Vec<PathBuf>, Vec<String>) {
        let specs = if spec.ends_with('`') {
            package_candidates_for_context(spec)
        } else {
            vec![PathBuf::from(spec)]
        };

        let mut candidates = Vec::new();
        let mut searched = Vec::new();

        for spec in specs {
            if spec.is_absolute() {
                searched.push(spec.display().to_string());
                candidates.push(spec);
                continue;
            }

            for root in self.load_search_roots() {
                let path = root.join(&spec);
                searched.push(path.display().to_string());
                candidates.push(path);
            }
        }

        (candidates, searched)
    }

    /// Evaluates an expression to a fixed point under the current session state.
    #[cold]
    #[inline(never)]
    pub fn evaluate(&mut self, expr: Expr) -> Result<Expr, EvalError> {
        let _entry = NativeStackEntry::enter();
        super::vm::machine::evaluate(self, expr)
    }
}

const EVALUATION_CYCLE_HISTORY_NODE_LIMIT: usize = 8;

pub(super) fn should_track_evaluation_cycle(expr: &Expr) -> bool {
    expr_node_count_with_limit(expr, EVALUATION_CYCLE_HISTORY_NODE_LIMIT).is_some()
}

pub(super) fn expr_node_count_with_limit(expr: &Expr, limit: usize) -> Option<usize> {
    fn walk(expr: &Expr, remaining: &mut usize) -> bool {
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;

        match expr {
            Expr::Atom(_) => true,
            Expr::Call { head, args } => {
                if !walk(head, remaining) {
                    return false;
                }
                args.iter().all(|arg| walk(arg, remaining))
            }
        }
    }

    let mut remaining = limit;
    walk(expr, &mut remaining).then_some(limit - remaining)
}

pub(super) fn symbol_generation_key(context: &str, name: &str) -> (String, String) {
    (context.to_string(), name.to_string())
}
