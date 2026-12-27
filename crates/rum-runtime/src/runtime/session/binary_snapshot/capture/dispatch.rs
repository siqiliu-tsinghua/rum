//! Access user defaults and cross-check the borrowed grammar in tests.
//! Only the borrowed image validator checks alpha-equivalent duplicates.
//! The evaluator's normalization would intern synthetic names during save.

use super::super::{Atom, Expr, Symbol};
use crate::runtime::is_system_symbol_name;

#[cfg(test)]
use super::super::{
    Result,
    rows::{Kind, Row},
};
#[cfg(test)]
use crate::runtime::{
    TaggedDefinitionTarget, classify_tagged_definition, collect_upset_target_symbols,
    definition_specificity,
};

#[inline]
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

// Equal-specificity rows stay in wire order within each (owner, kind).
#[cfg(test)]
#[derive(Default)]
pub(in crate::runtime::session::binary_snapshot) struct Dispatch {
    group: Option<(Symbol, Kind)>,
    last: Option<usize>,
}

#[cfg(test)]
impl Dispatch {
    pub(in crate::runtime::session::binary_snapshot) fn validate(
        &mut self,
        row: &Row<'_>,
    ) -> Result<()> {
        let owner = *row.owner;
        if self.group != Some((owner, row.kind)) {
            self.group = Some((owner, row.kind));
            self.last = None;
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
        Ok(())
    }
}
