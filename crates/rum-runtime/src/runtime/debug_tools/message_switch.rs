use std::collections::HashSet;

use super::*;

const SELECTOR_INDEX_THRESHOLD: usize = 16;

impl Session {
    pub(in crate::runtime) fn eval_on(&mut self, args: &[Expr]) -> Result<Expr, EvalError> {
        if starts_with_assert_switch(args) {
            self.asserts_enabled = true;
            if args.len() == 1 {
                return Ok(system_expr("Null"));
            }
        }

        self.eval_message_switch("On", args, true)
    }

    pub(in crate::runtime) fn eval_off(&mut self, args: &[Expr]) -> Result<Expr, EvalError> {
        if starts_with_assert_switch(args) {
            self.asserts_enabled = false;
            if args.len() == 1 {
                return Ok(system_expr("Null"));
            }
        }

        self.eval_message_switch("Off", args, false)
    }

    fn eval_message_switch(
        &mut self,
        symbol: &str,
        args: &[Expr],
        enabled: bool,
    ) -> Result<Expr, EvalError> {
        let Some(selectors) = normalize_message_switch_selectors(args) else {
            return Ok(self.invalid_call_with_arg_form(
                symbol,
                args,
                "expected one or more symbols, MessageName expressions, \"symbol::tag\" strings, or lists of those",
            ));
        };

        if selectors.is_empty() {
            return Ok(self.invalid_call_with_message(
                symbol,
                args,
                "argx",
                "expected at least 1 argument",
            ));
        }

        if enabled {
            remove_covered_selectors(&mut self.disabled_message_selectors, &selectors);
            self.refresh_memory_owner(
                crate::runtime::debug_tools::resources::MemoryOwner::DisabledMessageSelectors,
            );
        } else if selectors.len() <= SELECTOR_INDEX_THRESHOLD {
            for selector in selectors {
                if !self.disabled_message_selectors.contains(&selector) {
                    self.push_accounted_disabled_message_selectors(selector);
                }
            }
        } else {
            let fresh = new_selector_mask(&self.disabled_message_selectors, &selectors);
            for (selector, insert) in selectors.into_iter().zip(fresh) {
                if insert {
                    self.push_accounted_disabled_message_selectors(selector);
                }
            }
        }

        Ok(system_expr("Null"))
    }
}

fn selector_key(selector: &MessageSelector) -> (&str, Option<&str>) {
    (&selector.symbol, selector.tag.as_deref())
}

fn new_selector_mask(disabled: &[MessageSelector], selectors: &[MessageSelector]) -> Vec<bool> {
    // Off suppresses exact duplicates only. Borrow both lists until we know
    // which selectors to move into the session in their original order.
    let mut seen = HashSet::with_capacity(disabled.len() + selectors.len());
    seen.extend(disabled.iter().map(selector_key));
    selectors
        .iter()
        .map(|s| seen.insert(selector_key(s)))
        .collect()
}

fn remove_covered_selectors(disabled: &mut Vec<MessageSelector>, selectors: &[MessageSelector]) {
    if selectors.len() <= SELECTOR_INDEX_THRESHOLD || disabled.len() <= SELECTOR_INDEX_THRESHOLD {
        disabled.retain(|existing| !selectors.iter().any(|selector| selector.covers(existing)));
        return;
    }

    // As in MessageSelector::covers, an untagged request covers every tag
    // of the same symbol. A tagged request only covers the exact pair.
    let enabled: HashSet<_> = selectors.iter().map(selector_key).collect();
    disabled.retain(|existing| {
        let (symbol, tag) = selector_key(existing);
        !enabled.contains(&(symbol, None)) && (tag.is_none() || !enabled.contains(&(symbol, tag)))
    });
}

fn normalize_message_switch_selectors(args: &[Expr]) -> Option<Vec<MessageSelector>> {
    let mut selectors = Vec::new();

    for arg in args {
        selectors.extend(parse_message_selectors(arg)?);
    }

    Some(selectors)
}

fn starts_with_assert_switch(args: &[Expr]) -> bool {
    matches!(args.first(), Some(arg) if is_system_symbol_name(arg, "Assert"))
}
