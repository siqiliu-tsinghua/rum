//! Private v1 definitions image. The caller owns a fresh staging session.
//! Source snapshots and the host lifecycle do not enter this module.

use crate::runtime::{Atom, BigInt, Expr, Rational, SYSTEM_CONTEXT, Session, Symbol};
pub(in crate::runtime) use install::FrozenDefinition;
use namespace::Namespace;
use std::collections::BTreeSet;
use symbols::{Index, key};

mod capture;
mod install;
mod namespace;
mod rows;
mod symbols;
mod values;
mod wire;

type Result<T> = std::result::Result<T, &'static str>;

// Host integration is deliberately deferred. Compile both paths in normal
// builds so the first slice exercises the production representation.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::runtime) fn encode(session: &Session) -> Result<Vec<u8>> {
    let rows = capture::rows(session)?;
    let mut keys = BTreeSet::new();
    let mut nodes = values::Nodes::default();
    let mut order = install::Dispatch::default();
    for row in &rows {
        row.collect(&mut nodes, &mut keys)?;
        order.validate(session, row)?;
    }
    drop(order);
    let mut all = keys.clone();
    namespace::collect(session, &mut all);
    let index = Index::sorted(all)?;
    let mut used = index
        .keys
        .iter()
        .map(|k| keys.contains(k))
        .collect::<Vec<_>>();
    let mut owners = vec![false; index.keys.len()];
    for row in &rows {
        owners[index.index(key(row.owner))?] = true;
    }
    let namespace = Namespace::capture(session, &index, &owners)?;
    namespace.validate(&index, &owners, &mut used, None)?;
    let mut out = wire::Writer::new()?;
    index.write(&mut out)?;
    namespace.write(&mut out)?;
    out.section(0, |_| Ok(()))?;
    rows::write(&rows, &index, &mut out)?;
    out.section(0, |_| Ok(()))?;
    out.finish()
}

#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::runtime) fn import(bytes: &[u8], mut stage: Session) -> Result<Session> {
    capture::require_fresh(&stage)?;
    let [symbols, namespace, units, definitions, metadata] = wire::sections(bytes)?;
    units.require_empty()?;
    metadata.require_empty()?;
    let index = Index::read(symbols)?;
    let namespace = Namespace::read(namespace)?;
    let mut used = vec![false; index.keys.len()];
    let rows = rows::read(definitions, &index, &mut used)?;
    let mut owners = vec![false; index.keys.len()];
    for row in &rows {
        owners[row.owner] = true;
    }
    namespace.validate(&index, &owners, &mut used, Some(&stage))?;
    let symbols = index.intern()?;
    // A fresh configured stage may not have entered evaluation yet. Arm
    // only memory accounting, without starting an evaluation or timeout.
    let prior = stage.current_memory_limit;
    let limit = prior
        .into_iter()
        .chain(stage.resource_limits.eval_memory_limit)
        .min();
    if prior.is_none() && limit.is_some() {
        stage.current_memory_limit = limit;
        stage.note_accounting_arm();
    }
    namespace.install(&mut stage, &symbols)?;
    install::definitions(&mut stage, rows, &symbols)?;
    if let Some(limit) = limit {
        if stage
            .checkpoint_memory_proxy_bytes()
            .is_none_or(|held| held > limit)
        {
            return Err("restored definitions exceed memory limit");
        }
    }
    stage.current_memory_limit = prior;
    Ok(stage)
}

#[cfg(test)]
mod tests;
