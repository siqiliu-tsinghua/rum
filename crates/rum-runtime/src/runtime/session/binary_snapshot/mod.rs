//! Private v1 definitions image. The caller owns a fresh staging session.
//! Source snapshots and the host lifecycle do not enter this module.

use crate::runtime::{Atom, BigInt, Expr, Rational, SYSTEM_CONTEXT, Session, Symbol};
pub(in crate::runtime) use budget::Budget;
use budget::{Deadline, Phase};
pub(in crate::runtime) use install::{FrozenDefinition, FrozenValue};
use namespace::Namespace;
use std::collections::BTreeSet;
use symbols::{Index, key};

mod budget;
mod capture;
mod install;
mod matcher;
mod materialize;
mod namespace;
mod normalize;
mod rows;
mod symbols;
mod teardown;
mod validate;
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
    let mut order = capture::Dispatch::default();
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
pub(in crate::runtime) fn import(bytes: &[u8], stage: Session) -> Result<Session> {
    import_until(bytes, stage, Deadline::start()?)
}

fn import_until(bytes: &[u8], mut stage: Session, deadline: Deadline) -> Result<Session> {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    deadline.poll(Phase::Baseline)?;
    capture::require_fresh(&stage, &deadline)?;
    let prior = stage.current_memory_limit;
    let budget = Budget::arm(&mut stage, deadline)?;
    let result = restore(bytes, &mut stage, &budget).and_then(|()| {
        budget.poll(Phase::Finish)?;
        budget.check_stage(&stage)?;
        budget.poll(Phase::Finish)
    });
    if let Err(error) = result {
        budget.cleanup.stage(&mut stage);
        // Release session roots before the postorder handles in the budget.
        drop(stage);
        return Err(error);
    }
    stage.current_memory_limit = prior;
    Ok(stage)
}

fn restore(bytes: &[u8], stage: &mut Session, budget: &Budget) -> Result<()> {
    let [symbols, namespace, units, definitions, metadata] = wire::sections(bytes)?;
    units.require_empty()?;
    metadata.require_empty()?;
    let index = Index::read(symbols, budget)?;
    let namespace = Namespace::read(namespace, budget)?;
    let mut used = budget.flags(index.keys.len())?;
    let mut owners = budget.flags(index.keys.len())?;
    let rows = rows::read(definitions, &index, &mut used, &mut owners, budget)?;
    let checked = budget.scratch(|| {
        let protected = index.protected(stage, budget)?;
        namespace.validate(
            &index,
            &owners,
            &mut used,
            Some((stage, &protected, budget)),
        )?;
        validate::definitions(rows, &index, &protected, budget)
    })?;
    namespace.reserve_owners(stage, &owners, budget)?;
    let symbols = index.intern(budget)?;
    // Invalidate caches before creating any new definition slots. The
    // cold rebuild never consults or populates the evaluation caches.
    stage.bump_attribute_revision();
    namespace.install(stage, &symbols, budget)?;
    budget.check_stage(stage)?;
    install::definitions(stage, checked, &symbols, budget)
}

#[cfg(test)]
mod tests;
