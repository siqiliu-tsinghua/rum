//! An exact atom matcher can only accept an identical atom. Normalization
//! leaves atoms unchanged and always returns a call for a call, even under
//! Flat, Orderless and held heads. No candidate survives a scan or guest call.
use super::*;
use crate::runtime::vm::{bytecode::Program, resources::poll_guest};
use rum_core::{BigInt, IntValue};

const INDEX_THRESHOLD: usize = 32;

// ReplaceAt alone needs positions. Its storage also fits the index of a
// first-match traversal, keeping the ordinary cursor's parked size unchanged.
#[derive(rum_derive::FrameRootTrace)]
pub(super) enum Plan {
    Linear,
    Positions(Vec<Vec<isize>>),
    Atoms,
    Indexed(Box<[usize]>),
}

impl Plan {
    pub(super) fn position(&self, i: usize) -> Option<&[isize]> {
        match self {
            Self::Positions(paths) => paths.get(i).map(Vec::as_slice),
            _ => None,
        }
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Positions(paths) => {
                v.visit_vm_capacity(paths.capacity(), size_of::<Vec<isize>>());
                for p in paths {
                    v.visit_vm_capacity(p.capacity(), size_of::<isize>());
                }
            }
            Self::Indexed(indices) => v.visit_vm_capacity(indices.len(), size_of::<usize>()),
            Self::Linear | Self::Atoms => (),
        }
    }
}

// Use structural identity for lookup. Numeric ordering can conflate distinct
// representations, including Small(n) and an embedding's Big(n).
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    Small(i64),
    Big(&'a BigInt),
    Rational(&'a BigInt, &'a BigInt),
    String(&'a str),
    Symbol(Symbol),
}

fn key(atom: &Atom) -> Key<'_> {
    match atom {
        Atom::Integer(IntValue::Small(i)) => Key::Small(*i),
        Atom::Integer(IntValue::Big(i)) => Key::Big(i),
        Atom::Rational(r) => Key::Rational(r.numerator(), r.denominator()),
        Atom::String(s) => Key::String(s),
        Atom::Symbol(s) => Key::Symbol(*s),
    }
}

fn matcher_key(rule: &RewriteRule) -> Option<Key<'_>> {
    #[cfg(test)]
    tests::KEY_READS.set(tests::KEY_READS.get() + 1);
    match &rule.matcher {
        MatcherNode::Exact(Expr::Atom(atom)) => Some(key(atom)),
        _ => None,
    }
}

fn unobserved(s: &Session, program: &Program) -> bool {
    #[cfg(test)]
    if crate::runtime::vm::machine::probe::observing_turns()
        || crate::runtime::vm::machine::probe::POLL_HOOK
            .get()
            .is_some()
    {
        return false;
    }
    #[cfg(any(test, feature = "test-continuation-slots"))]
    if !s.engine.debug.observers.is_empty() {
        return false;
    }
    exact::unobserved(s, program)
        && s.monitor_scopes.is_empty()
        && !rum_core::repr_profile_enabled()
}

impl Rewrite {
    // Only Visit starts a traversal. ReplaceAt and ReplaceList enter Scan
    // directly, so their paths and all-answer collection stay linear.
    pub(super) fn prepare_scan(&mut self, s: &Session, p: &Program, root: &Expr) {
        if !matches!(root, Expr::Call { .. })
            || self.rules.is_empty()
            || !self
                .rules
                .iter()
                .all(|r| !r.delayed && r.guards.is_empty() && matcher_key(r).is_some())
            || !unobserved(s, p)
        {
            return;
        }
        self.plan = if self.rules.len() < INDEX_THRESHOLD
            || self.levels == Some(CasesLevelSpec::exact(0))
        {
            Plan::Atoms
        } else {
            let mut indices: Box<[usize]> = (0..self.rules.len()).collect();
            indices.sort_unstable_by_key(|&i| (matcher_key(&self.rules[i]), i));
            Plan::Indexed(indices)
        };
    }

    #[inline(always)]
    pub(super) fn first_rule(
        &mut self,
        s: &Session,
        p: &Program,
        expr: &Expr,
    ) -> Result<usize, (usize, EvalError)> {
        let next = match (&self.plan, expr) {
            (Plan::Atoms | Plan::Indexed(_), Expr::Call { .. }) => self.rules.len(),
            (Plan::Indexed(indices), Expr::Atom(atom)) => {
                // Equal keys are sorted by source index. The usual matcher,
                // substitution, tracing and traversal still own the hit.
                let wanted = Some(key(atom));
                let at = indices.partition_point(|&i| matcher_key(&self.rules[i]) < wanted);
                indices
                    .get(at)
                    .copied()
                    .filter(|&i| matcher_key(&self.rules[i]) == wanted)
                    .unwrap_or(self.rules.len())
            }
            _ => return Ok(0),
        };
        if !unobserved(s, p) {
            self.plan = Plan::Linear;
            return Ok(0);
        }
        // Scan(0) was already polled. Each skipped rejection schedules
        // another Scan at the same stack depth, including the terminal one.
        // A fault must leave that exact scan pending for the unwinder.
        if s.interrupt_armed || cfg!(test) {
            for i in 1..=next {
                if let Err(err) = poll_guest(s) {
                    self.plan = Plan::Linear;
                    return Err((i, err));
                }
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests;
