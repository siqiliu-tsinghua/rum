//! Validation and bulk rebuild for v1. Frozen rows carry their original
//! guards and dispatch position. No source-language assignment is involved.

use super::rows::{Kind, Pending, Row};
use super::{Atom, Expr, Result, Session, Symbol};
use crate::runtime::{
    TaggedDefinitionTarget, classify_tagged_definition, collect_pattern_name_mapping,
    collect_upset_target_symbols, definition_specificity, is_system_symbol_name,
    substitute_pattern_name_mapping,
};
use std::collections::{BTreeMap, HashSet};

fn user_default(lhs: &Expr) -> Option<&Symbol> {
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
pub(super) struct Dispatch {
    group: Option<(Symbol, Kind)>,
    last: Option<usize>,
    keys: HashSet<(Expr, Vec<Expr>)>,
}

impl Dispatch {
    pub(super) fn validate(
        &mut self,
        session: &Session,
        row: &Row<'_>,
    ) -> Result<TaggedDefinitionTarget> {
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
                Ok(TaggedDefinitionTarget::OwnValue(owner))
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
        Ok(expected)
    }
}

// Field privacy confines construction to this module. Each token is
// consumed once, after every row has passed the same checks used for save.
pub(in crate::runtime) struct FrozenDefinition {
    target: TaggedDefinitionTarget,
    delayed: bool,
    lhs: Expr,
    rhs: Expr,
    guards: Box<[Expr]>,
}

impl FrozenDefinition {
    fn checked(
        session: &Session,
        pending: Pending<'_>,
        symbols: &[Symbol],
        order: &mut Dispatch,
    ) -> Result<Self> {
        let owner = *symbols
            .get(pending.owner)
            .ok_or("invalid definition owner")?;
        let lhs = pending
            .lhs
            .map(|value| value.into_expr(symbols))
            .transpose()?;
        let rhs = pending.rhs.into_expr(symbols)?;
        let guards: Box<[_]> = pending
            .guards
            .into_iter()
            .map(|value| value.into_expr(symbols))
            .collect::<Result<_>>()?;
        let kind = pending.kind;
        let delayed = pending.delayed;
        let target = order.validate(
            session,
            &Row {
                owner: &owner,
                kind,
                delayed,
                lhs: lhs.as_ref(),
                rhs: &rhs,
                guards: &guards,
            },
        )?;
        let lhs = lhs.unwrap_or(Expr::Atom(Atom::Symbol(owner)));
        Ok(Self {
            target,
            delayed,
            lhs,
            rhs,
            guards,
        })
    }

    pub(in crate::runtime) fn into_parts(
        self,
    ) -> (TaggedDefinitionTarget, Expr, Expr, Box<[Expr]>, bool) {
        (self.target, self.lhs, self.rhs, self.guards, self.delayed)
    }
}

pub(super) fn definitions(
    stage: &mut Session,
    rows: Vec<Pending<'_>>,
    symbols: &[Symbol],
) -> Result<()> {
    let mut order = Dispatch::default();
    let checked = rows
        .into_iter()
        .map(|row| FrozenDefinition::checked(stage, row, symbols, &mut order))
        .collect::<Result<Vec<_>>>()?;
    drop(order);
    stage.bump_attribute_revision();
    for row in checked {
        stage.store_frozen_definition(row);
    }
    for (owner, definition) in &mut stage.definitions {
        definition.note_down_values_rebuilt(owner);
        definition.note_up_values_rebuilt();
        definition.note_sub_values_rebuilt();
    }
    stage.refresh_has_up_value_definitions();
    stage.rebuild_message_symbol_counts();
    stage.bump_evaluation_epoch();
    Ok(())
}
