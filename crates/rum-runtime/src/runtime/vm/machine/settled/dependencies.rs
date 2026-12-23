//! Compare the active symbol inputs of the canonical residual. A broad
//! change (or a dirty bloom collision) alone never forces a second issue.
//! Keep only the definition data, excluding compiled matchers and indices.
use super::*;
use crate::runtime::{
    Attribute, AttributeSet, base_head_symbol_of_nested_call, expr_as_symbol,
    upvalue_tag_symbol_at_position,
};
use rum_core::{Atom, Symbol};

pub(in crate::runtime::vm) mod guards;
mod inputs;
use crate::runtime::vm::bytecode::Stamp;

#[derive(Clone, PartialEq, Eq, rum_derive::FrameRootTrace)]
pub(super) enum Fact {
    Name(Symbol, AttributeSet),
    Read(Expr),
    Dynamic(Option<Expr>),
    Removed,
    Immediate(Expr),
    Delayed(Expr),
    Guard(Expr),
    Up(Expr, Expr, bool),
    Down(Expr, Expr, bool),
    Sub(Expr, Expr, bool),
}

// A declined condition can contribute reads to a subsequent failure.
// It never completes the user call or suppresses evaluation on its own.
#[derive(Clone, rum_derive::FrameRootTrace)]
pub(super) enum Proof {
    Selection(Snapshot),
    Condition(Vec<Fact>),
}

#[derive(Clone, rum_derive::FrameRootTrace)]
pub(super) struct Snapshot {
    producer: Option<Symbol>,
    arity: usize,
    epoch: Option<u64>,
    stamp: Stamp,
    facts: Vec<Fact>,
}

impl Proof {
    pub(super) fn read(
        s: &Session,
        value: &Expr,
        records: &mut Vec<Mark>,
        depth: usize,
        mut prior: Vec<Fact>,
    ) -> Self {
        let mut snapshot = Snapshot::read(s, value, Some((records, depth)));
        // An assignment in a later operand can make an earlier miss
        // reducible before the producer even runs. A live binding at an
        // active input needs evidence of the actual declined lookup.
        let inputs = Place::SelectionInputs(depth);
        let mut current = true;
        for m in records.iter() {
            if m.place != inputs {
                continue;
            }
            match &m.proof {
                Self::Condition(facts) => {
                    prior.extend(facts.iter().cloned());
                }
                Self::Selection(inner) => {
                    // A nested failure can have dependencies invisible in
                    // its canonical expression. Preserve its actual reads.
                    // Its nearest enclosing selection already carries
                    // these reads. Import each subtree only once.
                    if records.iter().any(|outer| {
                        outer.place == inputs
                            && matches!(outer.proof, Self::Selection(_))
                            && outer.path.len() < m.path.len()
                            && m.path.ends_with(&outer.path)
                    }) {
                        continue;
                    }
                    current &= inputs::at(value, &m.path).is_some_and(|expr| inner.valid(s, expr));
                    if let Some(first) = inner.facts.iter().position(|f| matches!(f, Fact::Read(_)))
                    {
                        prior.extend(inner.facts[first..].iter().cloned());
                    }
                }
            }
        }
        records.retain(|m| m.place != inputs || matches!(m.proof, Self::Selection(_)));
        if !prior.is_empty() {
            let mut now = Vec::new();
            Snapshot::recheck(&mut now, s, &prior);
            current &= now == prior;
        }
        if !current {
            snapshot.producer = None;
        }
        snapshot.facts.extend(prior);
        Self::Selection(snapshot)
    }

    pub(super) fn valid(&self, s: &Session, value: &Expr) -> bool {
        matches!(self, Self::Selection(snapshot) if snapshot.valid(s, value))
    }

    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Selection(snapshot) => {
                v.visit_vm_capacity(snapshot.facts.capacity(), size_of::<Fact>())
            }
            Self::Condition(queries) => v.visit_vm_capacity(queries.capacity(), size_of::<Fact>()),
        }
    }
}

impl Snapshot {
    fn read(s: &Session, value: &Expr, checking: Option<(&[Mark], usize)>) -> Self {
        // Revisit only the definition tables used at this call position. For
        // example a downvalue on a bare selector cannot turn it into an index.
        let (facts, prepared) = Self::literal(s, value)
            .or_else(|| Self::release_arity(s, value))
            .map(|facts| (facts, true))
            .unwrap_or_else(|| inputs::collect(s, value, checking));
        let (mut producer, arity) = Self::site(value);
        if !prepared {
            producer = None;
        }
        Self {
            producer,
            arity,
            epoch: Self::epoch(s),
            stamp: Stamp::new(s),
            facts,
        }
    }

    // Invalid ReleaseHold consumes a prepared argument count, never the
    // values in those slots. A direct Unevaluated payload may intentionally
    // still have an own value. Revalidate the actual lookup, not its children.
    fn release_arity(s: &Session, value: &Expr) -> Option<Vec<Fact>> {
        let Expr::Call { head, args } = value else {
            return None;
        };
        let n = expr_as_symbol(head)?;
        if args.len() == 1 || n.identity().is_some() || !n.is_system_name("ReleaseHold") {
            return None;
        }
        let mut facts = Vec::new();
        Self::lookup(&mut facts, s, head);
        Self::lookup(&mut facts, s, value);
        Some(facts)
    }

    // A scalar list with literal indices has just two names. Keep the
    // same facts in the same order as the general traversal, without
    // setting up the pending work and path stacks.
    fn literal(s: &Session, value: &Expr) -> Option<Vec<Fact>> {
        let Expr::Call { head, args } = value else {
            return None;
        };
        let [
            Expr::Call {
                head: list,
                args: items,
            },
            indices @ ..,
        ] = args.as_ref()
        else {
            return None;
        };
        let (head, list) = (expr_as_symbol(head)?, expr_as_symbol(list)?);
        if !list.is_system()
            || list.name() != "List"
            || head == list
            || !s.dynamic_own_values.is_empty()
            || s.definitions.contains_key(head)
            || s.definitions.contains_key(list)
            || indices
                .iter()
                .chain(items.iter())
                .any(|item| matches!(item, Expr::Call { .. } | Expr::Atom(Atom::Symbol(_))))
        {
            return None;
        }
        let attrs = s.attribute_set_for_symbol(head);
        if attrs.hold_attribute().holds_argument(0) {
            return None;
        }
        Some(vec![
            Fact::Name(*list, s.attribute_set_for_symbol(list)),
            Fact::Name(*head, attrs),
        ])
    }

    // A read of f[y] only depends on candidates that can participate in
    // that lookup. In particular adding the exact rule f[z] is not a change.
    fn lookup(facts: &mut Vec<Fact>, s: &Session, expr: &Expr) {
        match expr {
            Expr::Call { head, args } => {
                macro_rules! table {
                    ($name:expr, $rules:ident, $kind:ident) => {
                        if let Some(def) = s.definitions.get($name) {
                            for rule in &def.$rules {
                                if !s.definition_lhs_could_match_candidate(
                                    &rule.lhs,
                                    &rule.matcher,
                                    expr,
                                ) {
                                    continue;
                                }
                                if s.vm_nested_definition_match(
                                    &rule.lhs,
                                    &rule.matcher,
                                    rule.matcher_attribute_revision,
                                    expr,
                                )
                                .is_some_and(|decision| !decision.matched)
                                {
                                    continue;
                                }
                                facts.push(Fact::$kind(
                                    rule.lhs.clone(),
                                    rule.rhs.clone(),
                                    rule.delayed,
                                ));
                                facts.extend(rule.guards.iter().cloned().map(Fact::Guard));
                            }
                        }
                    };
                }
                if let Some(name) = expr_as_symbol(head) {
                    table!(name, down_values, Down);
                } else if let Some(name) = base_head_symbol_of_nested_call(head) {
                    table!(name, sub_values, Sub);
                }
                if s.has_up_value_definitions
                    && !expr_as_symbol(head).is_some_and(|name| {
                        s.attribute_set_for_symbol(name)
                            .contains(Attribute::HoldAllComplete)
                    })
                {
                    for name in args.iter().filter_map(upvalue_tag_symbol_at_position) {
                        table!(name, up_values, Up);
                    }
                }
            }
            Expr::Atom(Atom::Symbol(name)) => {
                facts.push(Fact::Name(*name, s.attribute_set_for_symbol(name)));
                if let Some(def) = s.definitions.get(name) {
                    facts.extend(def.own_value.iter().cloned().map(Fact::Immediate));
                    facts.extend(def.delayed_own_value.iter().cloned().map(Fact::Delayed));
                    facts.extend(def.own_value_guards().iter().cloned().map(Fact::Guard));
                }
                if let Some(binding) = s.dynamic_own_value_binding(name) {
                    facts.push(Fact::Dynamic(binding));
                } else if s.removed_symbols.contains(name) {
                    facts.push(Fact::Removed);
                }
            }
            Expr::Atom(_) => (),
        }
    }

    fn extend(facts: &mut Vec<Fact>, s: &Session, read: &Expr) {
        facts.push(Fact::Read(read.clone()));
        Self::lookup(facts, s, read);
    }

    fn recheck(now: &mut Vec<Fact>, s: &Session, prior: &[Fact]) {
        for fact in prior {
            if let Fact::Read(query) = fact {
                Self::extend(now, s, query);
            }
        }
    }

    // Dynamic frames can be pushed, changed and popped without a global
    // epoch tick. A saturated generation is never evidence of stability.
    fn epoch(s: &Session) -> Option<u64> {
        (s.dynamic_own_values.is_empty()
            && s.evaluation_epoch < u64::MAX
            && s.attribute_revision < u64::MAX)
            .then_some(s.evaluation_epoch)
    }

    fn site(value: &Expr) -> (Option<Symbol>, usize) {
        match value {
            Expr::Call { head, args } => (expr_as_symbol(head).copied(), args.len()),
            _ => (None, 0),
        }
    }

    pub(super) fn valid(&self, s: &Session, value: &Expr) -> bool {
        // The location carries the origin. Its producer must still be a
        // selection, even across invalidation of a compiled block.
        if self.producer.is_none() || Self::site(value) != (self.producer, self.arity) {
            return false;
        }
        if self.epoch.is_some() && self.epoch == Self::epoch(s) && self.stamp == Stamp::new(s) {
            return true;
        }
        let mut next = Self::read(s, value, None).facts;
        Self::recheck(&mut next, s, &self.facts);
        self.facts == next
    }
}

#[cfg(test)]
#[test]
fn settled_selection_literal_proof_agrees_with_the_general_walk() {
    let s = crate::runtime::test_builtins::session_with_test_control_builtins();
    for source in ["Part[{1},3]", "First[{}]", "Part[{},-1]", "Part[{1,2},3,0]"] {
        let bad = s.lower_text(source).unwrap();
        assert!(
            Snapshot::literal(&s, &bad)
                .is_some_and(|snapshot| snapshot == inputs::collect(&s, &bad, None).0),
            "{source}"
        );
    }
    for source in [
        "Part[{1},idx]",
        "Part[{a},2]",
        "Part[{{1}},2]",
        "Part[f[],2]",
    ] {
        assert!(
            Snapshot::literal(&s, &s.lower_text(source).unwrap()).is_none(),
            "{source}"
        );
    }
}
