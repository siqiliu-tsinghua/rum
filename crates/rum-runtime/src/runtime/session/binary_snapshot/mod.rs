//! Private v1 definitions image. The caller owns a fresh staging session.
//! Source snapshots and the host lifecycle do not enter this module.

use crate::runtime::{Atom, BigInt, Expr, Rational, SYSTEM_CONTEXT, Session, Symbol};
pub(in crate::runtime) use budget::Budget;
use budget::{Deadline, Phase};
pub(in crate::runtime) use install::{FrozenDefinition, FrozenValue};
use namespace::Namespace;
use std::collections::BTreeSet;
use symbols::{Index, key};

mod attachments;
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
mod units;
mod validate;
mod values;
mod wire;

type Result<T> = std::result::Result<T, &'static str>;

// Host integration is deliberately deferred. Compile both paths in normal
// builds to exercise the production representation.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::runtime) fn encode(session: &Session) -> Result<Vec<u8>> {
    encode_until(session, Deadline::start()?)
}

fn encode_until(session: &Session, deadline: Deadline) -> Result<Vec<u8>> {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let bytes = write(session, &deadline)?;
    // Release writer scratch, then check the entire borrowed image exactly
    // as on import. A saved Protected bit is data, not target protection.
    let budget = Budget::checking(deadline);
    read(&bytes, None, &budget)?;
    budget.poll(Phase::Finish)?;
    Ok(bytes)
}

fn write(session: &Session, deadline: &Deadline) -> Result<Vec<u8>> {
    deadline.poll(Phase::Capture)?;
    let mut keys = BTreeSet::new();
    let mut nodes = values::Nodes::default();
    let units = units::capture(session, &mut nodes, deadline, &mut keys)?;
    let rows = capture::rows(session, &units)?;
    let mut order = capture::Dispatch::default();
    for row in &rows {
        row.collect(&mut nodes, &mut keys, deadline)?;
        order.validate(row)?;
    }
    let attached = attachments::capture(session, &units, &mut nodes, &mut keys, deadline)?;
    namespace::collect(session, &mut keys);
    let index = Index::sorted(keys)?;
    let mut owners = Vec::new();
    owners
        .try_reserve_exact(index.keys.len())
        .map_err(|_| budget::ALLOCATION)?;
    owners.resize(index.keys.len(), false);
    for row in &rows {
        owners[index.index(key(row.owner))?] = true;
    }
    attached.mark(&index, &mut owners)?;
    let namespace = Namespace::capture(session, &index, &owners)?;
    let mut out = wire::Writer::new(deadline)?;
    index.write(&mut out)?;
    namespace.write(&mut out)?;
    units::write(&units.records, &index, &mut out)?;
    rows::write(&rows, &index, &mut out)?;
    attached.write(&index, &mut out)?;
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

struct Image<'a> {
    index: Index<'a>,
    namespace: Namespace<'a>,
    units: units::Units<'a>,
    owners: Vec<bool>,
    definitions: validate::Checked<'a>,
    attached: attachments::Attached<'a>,
}

fn read<'a>(bytes: &'a [u8], stage: Option<&Session>, budget: &Budget) -> Result<Image<'a>> {
    let [symbols, namespace, units, definitions, metadata] = wire::sections(bytes)?;
    let index = Index::read(symbols, budget)?;
    let namespace = Namespace::read(namespace, budget)?;
    let mut used = budget.flags(index.keys.len())?;
    let mut owners = budget.flags(index.keys.len())?;
    let mut decoder = values::Decoder::default();
    let mut units = units::Units::read(units, &mut decoder, &index, &mut used, budget)?;
    let mut rows = rows::read(
        definitions,
        &mut decoder,
        &index,
        &mut used,
        &mut owners,
        budget,
    )?;
    let protected = match stage {
        Some(stage) => index.protected(stage, budget)?,
        None => budget.flags(index.keys.len())?,
    };
    let attached = attachments::Attached::read(
        metadata,
        &mut decoder,
        &index,
        &mut used,
        &protected,
        budget,
    )?;
    if let Some(stage) = stage {
        attached.check_target(stage, &index, budget)?;
    }
    budget.scratch(|| {
        namespace.validate(
            &index,
            &owners,
            &attached,
            &mut used,
            stage.map(|s| (s, protected.as_slice())),
            budget,
        )
    })?;
    units.check(
        &index,
        &mut rows,
        &mut owners,
        &namespace,
        &attached,
        budget,
    )?;
    let definitions = budget.scratch(|| validate::definitions(rows, &index, &protected, budget))?;
    Ok(Image {
        index,
        namespace,
        units,
        owners,
        definitions,
        attached,
    })
}

fn restore(bytes: &[u8], stage: &mut Session, budget: &Budget) -> Result<()> {
    let Image {
        index,
        namespace,
        units,
        owners,
        definitions,
        attached,
    } = read(bytes, Some(stage), budget)?;
    attached.reserve(stage, units.attribute_count(), budget)?;
    units.reserve(stage, budget)?;
    namespace.reserve_owners(stage, &owners, budget)?;
    let symbols = index.intern(budget)?;
    // Invalidate caches before creating any new definition slots. The
    // cold rebuild never consults or populates the evaluation caches.
    stage.bump_attribute_revision();
    namespace.install(stage, &symbols, budget)?;
    units.install(stage, &symbols, budget)?;
    attached.install(stage, &symbols, budget)?;
    budget.check_stage(stage)?;
    install::definitions(stage, definitions, &symbols, budget)
}

#[cfg(test)]
mod tests;
