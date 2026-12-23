//! A qualified Replace may update the current level-one integer task in place.
//! The plan stores no leaf or match verdict. Each transition still takes a
//! separate checked VM turn, with the ordinary task exposed between turns.
use super::*;
use crate::runtime::vm::{bytecode::Program, guest::unobserved};
use rum_core::IntValue;

#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Domain {
    Other,
    Check,
    Qualified,
}

impl Domain {
    pub(super) fn for_head(name: &Symbol) -> Self {
        if name.is_system_name("Replace") && name.identity().is_none() {
            Self::Check
        } else {
            Self::Other
        }
    }
}

fn small(e: &Expr) -> bool {
    matches!(e, Expr::Atom(Atom::Integer(IntValue::Small(_))))
}

fn bare(s: &Session, name: &Symbol) -> bool {
    name.identity().is_none()
        && s.definitions.get(name).is_none_or(|d| d.is_empty())
        && !s.dynamic_own_values.iter().any(|f| f.symbol == *name)
        && !s.removed_symbols.contains(name)
        && !s.declared_stubs.contains(name)
}

fn standard(s: &Session, name: &Symbol) -> bool {
    bare(s, name)
        && s.builtin_dispatch_spec_for_symbol(name)
            .is_some_and(|spec| {
                let attrs = if spec.attributes.is_empty() {
                    default_system_attribute_set(name)
                } else {
                    spec.attributes
                };
                s.engine
                    .state(crate::runtime::vm::routes::descriptor(name), Some(spec))
                    == crate::runtime::vm::routes::State::Canonical
                    && spec.dispatch != BuiltinDispatch::Ordinary
                    && s.capability_policy().allows(spec.capability)
                    && s.attribute_set_for_symbol(name) == attrs
            })
}

impl Rewrite {
    pub(in crate::runtime::vm::reconstruct) fn admits_resident_leaf(&self) -> bool {
        matches!(self.domain, Domain::Qualified)
    }

    /// A qualified Replace proved the rule is one exact non-system symbol
    /// over a flat list of small integers, so no level-one leaf can match.
    /// In an unobserved session the root visit completes unchanged without
    /// staging a leaf visit and scan for every element.
    // Every child visits this guard. Keep the level check inline so
    // a leaf can reject the shortcut without a call.
    #[inline(always)]
    pub(in crate::runtime::vm::reconstruct) fn finish_resident_unchanged(
        &self,
        s: &Session,
        p: &Program,
        expr: &Expr,
        level: usize,
    ) -> bool {
        if level != 0
            || !matches!(self.domain, Domain::Qualified)
            || self.source != RuleApplicationSource::Replace
            || self.heads
            || self.levels != Some(CasesLevelSpec::exact(1))
            || self.rules.len() != 1
        {
            return false;
        }
        #[cfg(test)]
        if crate::runtime::vm::machine::probe::observing_turns()
            || crate::runtime::vm::machine::probe::POLL_HOOK
                .get()
                .is_some()
        {
            return false;
        }
        if !unobserved(p, s) {
            return false;
        }
        let Expr::Call { head, args: xs } = expr else {
            return false;
        };
        let Some(list) = expr_as_symbol(head) else {
            return false;
        };
        if !list.is_system_name("List")
            || !bare(s, list)
            || s.attribute_set_for_symbol(list) != default_system_attribute_set(list)
            || s.builtin_dispatch_spec_for_symbol(list)
                .is_some_and(|spec| spec.handler.is_some())
            || !(1..=4096).contains(&xs.len())
            || !xs.iter().all(small)
        {
            return false;
        }
        let rule = &self.rules[0];
        let Expr::Atom(Atom::Symbol(key)) = &rule.lhs else {
            return false;
        };
        if key.is_system()
            || rule.delayed
            || !rule.guards.is_empty()
            || !small(&rule.rhs)
            || !matches!(&rule.matcher, MatcherNode::Exact(e) if expr_as_symbol(e) == Some(key))
            || !bare(s, key)
            || !s.attribute_set_for_symbol(key).is_empty()
            || s.builtin_dispatch_spec_for_symbol(key).is_some()
            || !standard(s, &Symbol::system("Replace"))
            || !standard(s, &Symbol::system("Rule"))
        {
            return false;
        }
        true
    }

    pub(super) fn qualify_resident(
        &mut self,
        s: &Session,
        p: &Program,
        target: &Expr,
        args: &[Expr],
    ) {
        if !matches!(self.domain, Domain::Check)
            || self.heads
            || self.levels != Some(CasesLevelSpec::exact(1))
        {
            return;
        }
        let [_, raw, _] = args else { return };
        let (
            Expr::Call { head, args: xs },
            Expr::Call {
                head: h,
                args: pair,
            },
        ) = (target, raw)
        else {
            return;
        };
        let (Some(list), Some(operator)) = (expr_as_symbol(head), expr_as_symbol(h)) else {
            return;
        };
        if !list.is_system_name("List")
            || !operator.is_system_name("Rule")
            || !(1..=4096).contains(&xs.len())
        {
            return;
        }
        let ([rule], [Expr::Atom(Atom::Symbol(key)), rhs]) = (self.rules.as_slice(), pair.as_ref())
        else {
            return;
        };
        if key.is_system()
            || rule.delayed
            || !rule.guards.is_empty()
            || !small(rhs)
            || &rule.rhs != rhs
            || expr_as_symbol(&rule.lhs) != Some(key)
            || !matches!(&rule.matcher, MatcherNode::Exact(e) if expr_as_symbol(e) == Some(key))
        {
            return;
        }
        if !unobserved(p, s)
            || !bare(s, key)
            || !s.attribute_set_for_symbol(key).is_empty()
            || s.builtin_dispatch_spec_for_symbol(key).is_some()
            || !standard(s, &Symbol::system("Replace"))
            || !standard(s, operator)
            || !bare(s, list)
            || s.attribute_set_for_symbol(list) != default_system_attribute_set(list)
            || s.builtin_dispatch_spec_for_symbol(list)
                .is_some_and(|spec| spec.handler.is_some())
            || !xs.iter().all(small)
        {
            return;
        }
        self.domain = Domain::Qualified;
        #[cfg(test)]
        tests::note(tests::Turn::Root);
    }
}

impl Reconstruction {
    pub(in crate::runtime::vm::reconstruct) fn resident_leaf_turn(
        &mut self,
        s: &Session,
        p: &Program,
    ) -> bool {
        if !unobserved(p, s) {
            return false;
        }
        let (Some(r), Some(Work::Rewrite(task))) =
            (self.rewrite.as_deref_mut(), self.work.last_mut())
        else {
            return false;
        };
        match task {
            // A small integer has depth one regardless of Heads.
            Task::Visit(e, 1) if small(e) && r.levels.is_some_and(|l| l.matches(1, 1)) => {
                let leaf = std::mem::replace(e, Expr::small_integer(0));
                *task = Task::Scan(leaf, 1, 0);
                #[cfg(test)]
                tests::note(tests::Turn::Visit);
            }
            Task::Scan(e, 1, i @ 0) if small(e) => {
                let [rule] = r.rules.as_slice() else {
                    return false;
                };
                let candidate = s.normalize_match_expr(e);
                if s.definition_lhs_could_match_candidate(&rule.lhs, &rule.matcher, &candidate) {
                    return false;
                }
                *i = 1;
                #[cfg(test)]
                tests::note(tests::Turn::Reject);
            }
            Task::Scan(e, 1, 1) if small(e) && r.rules.len() == 1 => {
                let leaf = std::mem::replace(e, Expr::small_integer(0));
                self.work.truncate(self.work.len() - 1);
                r.completed.push((leaf, false));
                #[cfg(test)]
                tests::note(tests::Turn::Finish);
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
pub(super) fn note_shortcut() {
    tests::note_shortcut();
}

#[cfg(test)]
mod tests;
