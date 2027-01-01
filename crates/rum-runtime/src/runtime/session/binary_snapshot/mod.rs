//! Private v1 definitions image. The caller owns a fresh staging session.
//! Only the two cold Session methods cross the crate boundary.

use crate::runtime::{Atom, BigInt, Expr, Rational, SYSTEM_CONTEXT, Session, Symbol};
pub(in crate::runtime) use budget::Budget;
use budget::{Deadline, Phase};
pub(in crate::runtime) use install::{FrozenDefinition, FrozenValue};
pub(in crate::runtime) use matcher::{Pattern, pattern};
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

// Only these concrete entry points select the wire version. Keep the
// private codec generic through its leaves so its callers instantiate it
// downstream, outside the runtime's codegen units.
impl Session {
    #[doc(hidden)]
    #[cold]
    #[inline]
    pub fn encode_binary_snapshot(&self) -> Result<Vec<u8>> {
        encode::<1>(self)
    }

    /// Consume a fresh, configured stage. Only a complete import returns it.
    #[doc(hidden)]
    #[cold]
    #[inline]
    pub fn import_binary_snapshot(mut self, bytes: &[u8]) -> Result<Self> {
        self.clear_stock_extract();
        import::<1>(bytes, self)
    }
}

fn encode<const VERSION: u16>(session: &Session) -> Result<Vec<u8>> {
    encode_until(session, Deadline::<VERSION>::start()?)
}

fn encode_until<const VERSION: u16>(
    session: &Session,
    deadline: Deadline<VERSION>,
) -> Result<Vec<u8>> {
    let _entry = crate::runtime::native_stack_guard::NativeStackEntry::enter();
    let budget = Budget::checking(deadline);
    let bytes = budget.scratch(|| write(session, &budget))?;
    // Release writer scratch, then check the entire borrowed image exactly
    // as on import. A saved Protected bit is data, not target protection.
    read(&bytes, None, &budget)?;
    budget.poll(Phase::Finish)?;
    Ok(bytes)
}

fn write<const VERSION: u16>(session: &Session, budget: &Budget<VERSION>) -> Result<Vec<u8>> {
    let deadline = &budget.deadline;
    deadline.poll(Phase::Capture)?;
    let mut keys = BTreeSet::new();
    let mut nodes = values::Nodes::default();
    let units = units::capture(session, &mut nodes, deadline, &mut keys)?;
    let rows = capture::rows(session, &units)?;
    let mut order = validate::Order::default();
    for row in &rows {
        row.collect(&mut nodes, &mut keys, deadline)?;
        order.validate(row, budget)?;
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
    let namespace = Namespace::capture::<VERSION>(session, &index, &owners)?;
    let mut out = wire::Writer::new(deadline)?;
    index.write(&mut out)?;
    namespace.write(&mut out)?;
    units::write(&units.records, &index, &mut out)?;
    rows::write(&rows, &index, &mut out)?;
    attached.write(&index, &mut out)?;
    out.finish()
}

fn import<const VERSION: u16>(bytes: &[u8], stage: Session) -> Result<Session> {
    import_until(bytes, stage, Deadline::<VERSION>::start()?)
}

fn import_until<const VERSION: u16>(
    bytes: &[u8],
    mut stage: Session,
    deadline: Deadline<VERSION>,
) -> Result<Session> {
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

fn read<'a, const VERSION: u16>(
    bytes: &'a [u8],
    stage: Option<&Session>,
    budget: &Budget<VERSION>,
) -> Result<Image<'a>> {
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

fn restore<const VERSION: u16>(
    bytes: &[u8],
    stage: &mut Session,
    budget: &Budget<VERSION>,
) -> Result<()> {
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
    stage.invalidate_attribute_sets();
    stage.invalidate_stage_epoch();
    namespace.install(stage, &symbols, budget)?;
    units.install(stage, &symbols, budget)?;
    attached.install(stage, &symbols, budget)?;
    budget.check_stage(stage)?;
    install::definitions(stage, definitions, &symbols, budget)
}

#[cfg(test)]
mod tests;
