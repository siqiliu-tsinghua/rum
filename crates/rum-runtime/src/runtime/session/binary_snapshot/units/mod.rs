//! Section 3. Unit contexts are sorted. Public and package-scope links
//! preserve declaration order. Private (name, link) pairs use name order.
//! The last field is one prefix value, the unrewritten DefinePackage call.

use super::{
    Namespace, Result, SYSTEM_CONTEXT, Session, Symbol,
    attachments::Attached,
    budget::{Budget, Phase},
    rows::Pending,
    symbols::{Index, valid_context},
    validate::Tree,
    values::{Decoder, Node},
    wire::Section,
};
use crate::runtime::{
    AttributeSet,
    scoping::{identity::FreshClass, packages::SourceUnit},
};

mod capture;
mod install;
mod wrapper;
pub(super) use capture::{capture, write};

pub(super) struct Captured<'a> {
    pub(super) records: Vec<&'a SourceUnit>,
    private: std::collections::HashSet<Symbol>,
    pub(super) exports: std::collections::HashSet<Symbol>,
}

pub(super) struct Units<'a> {
    records: Vec<Unit<'a>>,
    attributes: Vec<(usize, AttributeSet)>,
}

struct Unit<'a> {
    context: &'a str,
    public: Vec<usize>,
    scope: Vec<usize>,
    private: Vec<usize>,
    wrapper: Vec<Node<'a>>,
}

#[inline]
fn sealed(id: u64) -> bool {
    FreshClass::from_fresh_id(id) == Some(FreshClass::Sealed)
}

fn require_no_seals<const VERSION: u16>(index: &Index<'_>, budget: &Budget<VERSION>) -> Result<()> {
    for &(_, _, id) in &index.keys {
        budget.poll(Phase::Units)?;
        if sealed(id) {
            return Err("unsupported sealed identity");
        }
    }
    Ok(())
}

impl<'a> Units<'a> {
    pub(super) fn read<const VERSION: u16>(
        section: Section<'a, VERSION>,
        decoder: &mut Decoder,
        index: &Index<'a>,
        used: &mut [bool],
        budget: &Budget<VERSION>,
    ) -> Result<Self> {
        if section.count == 0 || section.data.rest().is_empty() {
            section.require_empty()?;
            require_no_seals(index, budget)?;
            return Ok(Self {
                records: Vec::new(),
                attributes: Vec::new(),
            });
        }
        let Section { count, mut data } = section;
        let mut records = budget.vec(count)?;
        let mut last = None;
        // Every target belongs to a single declaration or private slot.
        let mut remaining = index.keys.len();
        for _ in 0..count {
            budget.poll(Phase::Units)?;
            let context = data.text()?;
            if !context.is_ascii()
                || !valid_context(context)
                || context == SYSTEM_CONTEXT
                || last.is_some_and(|prev| prev >= context)
            {
                return Err("invalid, unsorted or duplicate unit context");
            }
            last = Some(context);
            let mut tier = |suffix: &str, private: bool| -> Result<Vec<usize>> {
                let n = data.index()?;
                remaining = remaining.checked_sub(n).ok_or("too many unit links")?;
                let mut links = budget.vec(n)?;
                let mut previous = None;
                for _ in 0..n {
                    budget.poll(Phase::Units)?;
                    let slot = private.then(|| data.text()).transpose()?;
                    let i = data.index()?;
                    let (ctx, name, id) = index.get(i)?;
                    if ctx.strip_prefix(context) != Some(suffix) {
                        return Err("wrong unit link context");
                    }
                    if let Some(slot) = slot {
                        if !sealed(id)
                            || name != slot
                            || previous.is_some_and(|(prior, rank)| prior >= name || rank != id)
                        {
                            return Err("invalid private slot");
                        }
                        previous = Some((name, id + 1));
                    } else if id != 0 {
                        return Err("non-plain unit export");
                    }
                    used[i] = true;
                    links.push(i);
                }
                Ok(links)
            };
            let public = tier("", false)?;
            let scope = tier("PackageScope`", false)?;
            let private = tier("Private`", true)?;
            let mut wrapper = Vec::new();
            decoder.read(&mut data, &mut wrapper, used, budget)?;
            records.push(Unit {
                context,
                public,
                scope,
                private,
                wrapper,
            });
        }
        data.finish()?;
        Ok(Self {
            records,
            attributes: Vec::new(),
        })
    }

    pub(super) fn check<const VERSION: u16>(
        &mut self,
        index: &Index<'a>,
        rows: &mut Vec<Pending<'a>>,
        owners: &mut [bool],
        namespace: &Namespace<'_>,
        attached: &Attached<'_>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        budget.scratch(|| self.links(index, rows, owners, namespace, attached, budget))?;
        if self.records.is_empty() {
            return Ok(());
        }
        wrapper::derive(self, index, rows, owners, budget)
    }

    // An unowned row can hold leaks from any units. A unit's own rows
    // may refer only to its own seal. The symbol index, never a spelling,
    // determines the process handle used throughout the frozen values.
    fn links<const VERSION: u16>(
        &self,
        index: &Index<'_>,
        rows: &[Pending<'_>],
        owners: &[bool],
        namespace: &Namespace<'_>,
        attached: &Attached<'_>,
        budget: &Budget<VERSION>,
    ) -> Result<()> {
        if self.records.is_empty() {
            for (owner, _) in attached.links() {
                budget.poll(Phase::Relink)?;
                if !owners[owner] && !namespace.reserved(owner) {
                    return Err("unattached metadata owner");
                }
            }
            return Ok(());
        }
        let mut units = budget.vec(index.keys.len())?;
        units.resize(index.keys.len(), None);
        for (unit, record) in self.records.iter().enumerate() {
            for &i in record
                .public
                .iter()
                .chain(&record.scope)
                .chain(&record.private)
            {
                budget.poll(Phase::Relink)?;
                if units[i].replace(unit).is_some() {
                    return Err("duplicate unit link");
                }
            }
        }
        for (i, &(_, _, id)) in index.keys.iter().enumerate() {
            budget.poll(Phase::Relink)?;
            if sealed(id) && units[i].is_none() {
                return Err("orphaned sealed symbol");
            }
        }
        let check = |unit, node| -> Result<()> {
            budget.poll(Phase::Relink)?;
            if let Node::Symbol(i) = node {
                if sealed(index.get(i)?.2) && units[i] != Some(unit) {
                    return Err("cross-unit sealed reference");
                }
            }
            Ok(())
        };
        for (owner, links) in attached.links() {
            budget.poll(Phase::Relink)?;
            if sealed(index.get(owner)?.2) {
                return Err("private metadata owner");
            }
            if let Some(unit) = units[owner] {
                for node in links {
                    check(unit, node)?;
                }
            } else if !owners[owner] && !namespace.reserved(owner) {
                return Err("unattached metadata owner");
            }
        }
        for row in rows {
            budget.poll(Phase::Relink)?;
            let mut owner = row.owner;
            if index.get(owner)?.0 == SYSTEM_CONTEXT {
                // Default's first argument is the user whose default it stores.
                let (_, mut args, _) = Tree(&row.tokens).call().ok_or("invalid user default")?;
                owner = Tree::pop(&mut args)
                    .and_then(Tree::symbol)
                    .ok_or("invalid user default")?;
            }
            if sealed(index.get(owner)?.2) {
                return Err("private state in definition section");
            }
            if let Some(unit) = units[owner] {
                for &node in &row.tokens {
                    check(unit, node)?;
                }
            }
        }
        Ok(())
    }
}
