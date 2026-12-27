//! Select visible state. Installation records describe the target's own
//! baseline. A partially supported payload must never look like a success.

mod dispatch;
#[cfg(test)]
pub(super) use dispatch::Dispatch;

use super::budget::{Deadline, Phase};
use super::rows::{Kind, Row};
use super::units::Captured;
use super::wire::MAX_ROWS;
use super::{Result, Session, Symbol};
use crate::runtime::SymbolDefinition;

#[inline]
fn installed_own(session: &Session, owner: &Symbol, definition: &SymbolDefinition) -> bool {
    owner.is_system()
        && session.installed_system_own_values.contains(owner)
        && definition.own_value.is_some()
        && definition.delayed_own_value.is_none()
        && definition.own_value_guards.is_none()
        && definition.up_values.is_empty()
        && definition.down_values.is_empty()
        && definition.sub_values.is_empty()
}

// An installed prefix may coexist with user Default[f, ...] rows. Its
// original order and values are checked independently of the user suffix.
#[inline]
fn installed_prefix(
    session: &Session,
    owner: &Symbol,
    definition: &SymbolDefinition,
) -> Result<usize> {
    let Some(installed) = session.installed_system_down_values.get(owner) else {
        return Ok(0);
    };
    for (i, (lhs, rhs)) in installed.iter().enumerate() {
        let entry = definition
            .down_values
            .get(i)
            .ok_or("missing installed default")?;
        if entry.delayed || !entry.guards.is_empty() || &entry.lhs != lhs || &entry.rhs != rhs {
            return Err("modified installed default");
        }
    }
    Ok(installed.len())
}

#[inline]
fn installed_down(session: &Session, owner: &Symbol, definition: &SymbolDefinition) -> bool {
    owner.is_system()
        && definition.own_value.is_none()
        && definition.delayed_own_value.is_none()
        && definition.own_value_guards.is_none()
        && definition.up_values.is_empty()
        && definition.sub_values.is_empty()
        && session.installed_system_down_values.contains_key(owner)
        && installed_prefix(session, owner, definition) == Ok(definition.down_values.len())
}

#[inline]
pub(super) fn rows<'a>(session: &'a Session, units: &Captured<'_>) -> Result<Vec<Row<'a>>> {
    let mut definitions: Vec<_> = session.definitions.iter().collect();
    definitions.sort_unstable_by_key(|(owner, _)| **owner);
    let mut rows = Vec::new();
    for (owner, definition) in definitions {
        if units.private_owner(owner)?
            || installed_own(session, owner, definition)
            || installed_down(session, owner, definition)
        {
            continue;
        }
        let installed = installed_prefix(session, owner, definition)?;
        let own = match (&definition.own_value, &definition.delayed_own_value) {
            (None, None) if definition.own_value_guards.is_none() => None,
            (Some(rhs), None) => Some((false, rhs)),
            (None, Some(rhs)) => Some((true, rhs)),
            _ => return Err("invalid own value storage"),
        };
        if owner.is_system()
            && (owner.name() != "Default"
                || own.is_some()
                || !definition.up_values.is_empty()
                || !definition.sub_values.is_empty()
                || definition.down_values.is_empty())
        {
            return Err("unsupported System definition");
        }
        if let Some((delayed, rhs)) = own {
            rows.push(Row {
                owner,
                kind: Kind::Own,
                delayed,
                lhs: None,
                rhs,
                guards: definition.own_value_guards(),
            });
        }
        rows.extend(definition.up_values.iter().map(|v| Row {
            owner,
            kind: Kind::Up,
            delayed: v.delayed,
            lhs: Some(&v.lhs),
            rhs: &v.rhs,
            guards: &v.guards,
        }));
        for v in &definition.down_values[installed..] {
            // Default stores a private mutation under a System owner.
            if owner.is_system() {
                let target = dispatch::user_default(&v.lhs).ok_or("invalid user default")?;
                if units.private_owner(target)? {
                    continue;
                }
            }
            rows.push(Row {
                owner,
                kind: Kind::Down,
                delayed: v.delayed,
                lhs: Some(&v.lhs),
                rhs: &v.rhs,
                guards: &v.guards,
            });
        }
        rows.extend(definition.sub_values.iter().map(|v| Row {
            owner,
            kind: Kind::Sub,
            delayed: v.delayed,
            lhs: Some(&v.lhs),
            rhs: &v.rhs,
            guards: &v.guards,
        }));
        if rows.len() > MAX_ROWS {
            return Err("too many definition rows");
        }
    }
    Ok(rows)
}

pub(super) fn require_fresh<const VERSION: u16>(
    stage: &Session,
    deadline: &Deadline<VERSION>,
) -> Result<()> {
    if stage.active_accepted_request.is_some()
        || stage.pending_input_request.is_some()
        || !stage.pending_suspension.is_none()
        || !stage.queued_input_responses.is_empty()
        || !stage.sealed_units.is_empty()
        || !stage.declared_stubs.is_empty()
        || !stage.removed_symbols.is_empty()
        || !stage.symbol_generations.is_empty()
        || !stage.gc_candidate_gensyms.is_empty()
        || stage.next_generated_symbol_id != 0
    {
        return Err("staging session contains user state");
    }
    for (owner, definition) in &stage.definitions {
        deadline.poll(Phase::Baseline)?;
        if !installed_own(stage, owner, definition) && !installed_down(stage, owner, definition) {
            return Err("staging session contains user state");
        }
    }
    Ok(())
}
