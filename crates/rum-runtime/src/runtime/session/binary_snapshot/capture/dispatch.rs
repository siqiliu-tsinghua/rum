//! Check dispatch precedence and rule identity on save, using the same
//! helpers as the evaluator. Import does this on borrowed records instead.

use super::super::{
    Atom, Expr, Result, Session, Symbol,
    rows::{Kind, Row},
};
use crate::runtime::{
    TaggedDefinitionTarget, classify_tagged_definition, collect_pattern_name_mapping,
    collect_upset_target_symbols, definition_specificity, is_system_symbol_name,
    substitute_pattern_name_mapping,
};
use std::collections::{BTreeMap, HashSet};

pub(super) fn user_default(lhs: &Expr) -> Option<&Symbol> {
    let Expr::Call { head, args } = lhs else {
        return None;
    };
    if !is_system_symbol_name(head, "Default") {
        return None;
    }
    let Expr::Atom(Atom::Symbol(target)) = args.first()? else {
        return None;
    };
    (!target.is_system()).then_some(target)
}

// Dispatch order and uniqueness are per (owner, kind). Equal-specificity
// rows stay in wire order. Rule identity includes alpha-renamed guards.
#[derive(Default)]
pub(in crate::runtime::session::binary_snapshot) struct Dispatch {
    group: Option<(Symbol, Kind)>,
    last: Option<usize>,
    keys: HashSet<(Expr, Vec<Expr>)>,
}

impl Dispatch {
    pub(in crate::runtime::session::binary_snapshot) fn validate(
        &mut self,
        session: &Session,
        row: &Row<'_>,
    ) -> Result<()> {
        let owner = *row.owner;
        if self.group != Some((owner, row.kind)) {
            self.group = Some((owner, row.kind));
            self.last = None;
            self.keys = HashSet::new();
        }
        if owner.is_system() {
            let target = row
                .lhs
                .and_then(user_default)
                .ok_or("invalid user default")?;
            if owner.name() != "Default"
                || row.kind != Kind::Down
                || session.symbol_is_protected(target)
            {
                return Err("System or protected override");
            }
        } else if session.symbol_is_protected(&owner) {
            return Err("protected definition");
        }
        let Some(lhs) = row.lhs else {
            return if row.kind == Kind::Own {
                Ok(())
            } else {
                Err("missing rule lhs")
            };
        };
        let expected = match row.kind {
            Kind::Own => return Err("unexpected own lhs"),
            Kind::Up => TaggedDefinitionTarget::UpValue(owner),
            Kind::Down => TaggedDefinitionTarget::DownValue(owner),
            Kind::Sub => TaggedDefinitionTarget::SubValue(owner),
        };
        if classify_tagged_definition(&owner, lhs) != Ok(expected.clone())
            && !(row.kind == Kind::Up && collect_upset_target_symbols(lhs).contains(&owner))
        {
            return Err("frozen lhs does not match definition owner or kind");
        }
        if !owner.is_system() {
            let specificity = definition_specificity(lhs);
            if self.last.is_some_and(|last| last < specificity) {
                return Err("invalid definition dispatch order");
            }
            self.last = Some(specificity);
        }
        let mut mapping = BTreeMap::new();
        collect_pattern_name_mapping(lhs, &mut mapping, &mut 0);
        let normalize = |value: &Expr| {
            if mapping.is_empty() {
                value.clone()
            } else {
                substitute_pattern_name_mapping(value, &mapping)
            }
        };
        if !self
            .keys
            .insert((normalize(lhs), row.guards.iter().map(normalize).collect()))
        {
            return Err("duplicate rule identity");
        }
        Ok(())
    }
}
