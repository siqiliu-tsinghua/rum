use super::*;

impl Session {
    pub(in crate::runtime) fn vm_context_symbol(
        &mut self,
        symbol: Symbol,
    ) -> Option<Result<Expr, EvalError>> {
        if !symbol.is_system() {
            return None;
        }
        Some(Ok(match symbol.name() {
            "$Context" => Expr::string(self.current_context.clone()),
            "$ContextPath" => {
                let contexts = self
                    .context_path
                    .iter()
                    .cloned()
                    .map(Expr::string)
                    .collect::<Vec<_>>();
                Expr::call(system_expr("List"), contexts)
            }
            "$Packages" => {
                let packages = self
                    .loaded_packages
                    .iter()
                    .cloned()
                    .map(Expr::string)
                    .collect::<Vec<_>>();
                Expr::call(system_expr("List"), packages)
            }
            "$InputFileName" => Expr::string(
                self.load_stack
                    .last()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
            ),
            "$Path" => {
                let paths = self
                    .package_search_paths
                    .iter()
                    .map(|path| Expr::string(path.display().to_string()))
                    .collect::<Vec<_>>();
                Expr::call(system_expr("List"), paths)
            }
            "$MessageList" => {
                let messages = self.current_message_list();
                Expr::call(system_expr("List"), messages)
            }
            _ => return None,
        }))
    }

    pub(in crate::runtime) fn push_dynamic_own_value_binding(
        &mut self,
        symbol: Symbol,
        value: Option<Expr>,
    ) -> usize {
        let depth = self.dynamic_own_values.len();
        self.dynamic_own_values
            .push(DynamicOwnValueFrame { symbol, value });
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::DynamicOwnValues,
        );
        depth
    }

    pub(in crate::runtime) fn truncate_dynamic_own_value_bindings(&mut self, depth: usize) {
        if depth >= self.dynamic_own_values.len() {
            return;
        }

        self.dynamic_own_values.truncate(depth);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::DynamicOwnValues,
        );
    }

    pub(in crate::runtime) fn replace_dynamic_own_value_binding(
        &mut self,
        symbol: Symbol,
        depth: usize,
        value: Expr,
    ) -> bool {
        let Some(frame) = self.dynamic_own_values.get_mut(depth) else {
            return false;
        };
        if frame.symbol != symbol {
            return false;
        }
        frame.value = Some(value);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::DynamicOwnValues,
        );
        true
    }

    pub(in crate::runtime) fn dynamic_own_value_binding(
        &self,
        symbol: &Symbol,
    ) -> Option<Option<Expr>> {
        self.dynamic_own_values
            .iter()
            .rev()
            .find(|frame| frame.symbol == *symbol)
            .map(|frame| frame.value.clone())
    }

    pub(in crate::runtime) fn dynamic_scope_symbol_state_is_clean(&self, symbol: &Symbol) -> bool {
        self.definitions.get(symbol).is_none()
            && !self.attributes.contains_key(symbol)
            && !self.options.contains_key(symbol)
            && !self.syntax_information.contains_key(symbol)
            && self
                .message_symbol_counts
                .get(symbol)
                .copied()
                .unwrap_or_default()
                == 0
    }

    pub(in crate::runtime) fn clear_dynamic_scope_symbol_side_effects(&mut self, symbol: &Symbol) {
        let current_had_up_values = self
            .definitions
            .get(symbol)
            .is_some_and(|definition| !definition.up_values.is_empty());
        if self.definitions.remove(symbol).is_some() {
            self.bump_evaluation_epoch_for_symbol(symbol);
        }
        if current_had_up_values {
            self.refresh_has_up_value_definitions();
        }

        if self.attributes.remove(symbol).is_some() {
            self.bump_attribute_revision();
        }
        self.options.remove(symbol);
        self.refresh_memory_owner(crate::runtime::debug_tools::resources::MemoryOwner::Options);
        self.syntax_information.remove(symbol);
        self.refresh_memory_owner(
            crate::runtime::debug_tools::resources::MemoryOwner::SyntaxInformation,
        );

        if self
            .message_symbol_counts
            .get(symbol)
            .copied()
            .unwrap_or_default()
            > 0
        {
            self.message_definitions
                .retain(|key, _| key.symbol != *symbol);
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::MessageDefinitions,
            );
            self.rebuild_message_symbol_counts();
        }
    }

    pub(super) fn has_dynamic_own_value_binding(&self, symbol: &Symbol) -> bool {
        self.dynamic_own_values
            .iter()
            .rev()
            .any(|frame| frame.symbol == *symbol)
    }

    fn current_message_list(&self) -> Vec<Expr> {
        if let Some(checkpoint) = self
            .current_message_list_checkpoint
            .filter(|_| self.current_message_list_dirty)
        {
            return self
                .messages
                .after(checkpoint)
                .cloned()
                .map(held_runtime_message_name_expr)
                .collect();
        }

        self.last_message_list
            .iter()
            .cloned()
            .map(held_runtime_message_name_expr)
            .collect()
    }
}
