//! Optional's present arm includes the remaining arguments. Omission instead
//! matches the inner pattern against the default alone, then tries the rest
//! against the original input. Guard decline, not a default-pattern mismatch,
//! advances the exact Default lookup.
use super::arguments::Argument;
use super::attributed::Head;
use super::matching::Test;
use super::*;

impl Reconstruction {
    pub(super) fn optional(
        &mut self,
        head: Head,
        optional: CompiledOptionalPattern,
        rest: Vec<MatcherArg>,
        parts: SharedArgs,
    ) {
        let mut choices = Vec::new();
        if !parts.is_empty() {
            let present = std::iter::once(optional.inner.as_ref())
                .chain(&rest)
                .cloned()
                .collect();
            choices.push(vec![head.rest(present, parts.clone())]);
        }
        choices.push(vec![
            Test::Argument(Box::new(Argument::Optional(head.clone(), optional))),
            head.rest(rest, parts),
        ]);
        self.choices(choices);
    }

    pub(super) fn omission(
        &mut self,
        s: &Session,
        mode: Head,
        optional: CompiledOptionalPattern,
        base: usize,
    ) {
        let inner = optional.inner;
        match optional.default {
            CompiledOptionalDefault::Explicit(value) => self.default_value(mode, *inner, value),
            CompiledOptionalDefault::UnavailableImplicit => self.matched = false,
            CompiledOptionalDefault::Implicit { head, position } => {
                let Some(d) = s.definitions.get(&Symbol::system("Default")) else {
                    self.matched = false;
                    return;
                };
                // Capture the exact-value candidates now. A guard can mutate
                // the table or suspend, but cannot change this lookup's order.
                let mut candidates = Vec::new();
                for args in [
                    vec![head.clone(), Expr::integer(position.into())],
                    vec![head],
                ] {
                    let lhs = Expr::call(system_expr("Default"), args);
                    for r in d.down_values.iter().filter(|r| r.lhs == lhs) {
                        candidates.push((r.rhs.clone(), r.guards.to_vec().into()));
                    }
                }
                candidates.reverse();
                self.argument(Argument::DefaultValue(mode, inner, base));
                self.next_default(candidates);
            }
        }
    }

    pub(super) fn next_default(&mut self, mut candidates: Vec<(Expr, SharedArgs)>) {
        let Some((rhs, guards)) = candidates.pop() else {
            self.matched = false;
            return;
        };
        self.matched = true;
        if guards.is_empty() {
            self.work.push(Work::Eval(rhs));
        } else {
            self.argument(Argument::DefaultGuards(rhs, candidates));
            for guard in guards.iter().rev() {
                // The Default rule owns no caller pattern bindings.
                self.work
                    .push(Work::Match(Test::DefaultGuard(guard.clone())));
            }
        }
    }

    pub(super) fn default_value(&mut self, head: Head, inner: MatcherArg, value: Expr) {
        let parts = match sequence_items(&value) {
            Some(items) => items.to_vec().into(),
            None => SharedArgs::new(vec![value]),
        };
        if head.orderless {
            let actions = head.selected(&inner, parts);
            self.work.extend(actions.into_iter().rev().map(Work::Match));
        } else {
            self.work.push(Work::Match(head.rest(vec![inner], parts)));
        }
    }
}
