//! A write needs the original rules, including the heads of delayed siblings.
//! A read cursor alone would lose those heads and could warm the lookup cache.
use super::*;
use plan::Entry;

impl Entry<'_> {
    // Literal associations inside delayed rules can still contain rule lists,
    // nested bundles and repeated keys. Walk only their syntax, never the bodies.
    fn visit<'a>(
        budget: &mut Budget<'_>,
        mut items: &'a [Expr],
        mut accept: impl FnMut(&mut Budget<'_>, Entry<'a>) -> Result<(), EvalError>,
    ) -> Result<bool, EvalError> {
        let mut pending = Vec::new();
        let mut until_poll = POLL_STRIDE;
        loop {
            let Some((item, rest)) = items.split_first() else {
                let Some(next) = pending.pop() else {
                    return Ok(true);
                };
                items = next;
                continue;
            };
            until_poll -= 1;
            if until_poll == 0 {
                budget.poll()?;
                until_poll = POLL_STRIDE;
            }
            let Expr::Call { head, args } = item else {
                return Ok(false);
            };
            if let Some((key, value)) = flat_association_rule_parts(item) {
                accept(
                    budget,
                    Entry {
                        rule: item,
                        key,
                        value,
                        delayed: is_system_symbol_name(head, "RuleDelayed"),
                    },
                )?;
                items = rest;
            } else if is_system_symbol_name(head, "Association")
                || is_system_symbol_name(head, heads::structure::LIST)
            {
                if !rest.is_empty() {
                    budget.push(&mut pending, rest)?;
                }
                items = args;
            } else {
                return Ok(false);
            }
        }
    }

    pub(super) fn valid(budget: &mut Budget<'_>, items: &[Expr]) -> Result<bool, EvalError> {
        Self::visit(budget, items, |_, _| Ok(()))
    }

    pub(super) fn entries<'a>(
        budget: &mut Budget<'_>,
        items: &'a [Expr],
    ) -> Result<Option<Vec<Entry<'a>>>, EvalError> {
        // Canonical insertion order is the first slot and the last rule.
        let mut entries: Vec<Entry<'a>> = Vec::new();
        let mut index = HashMap::new();
        let valid = Self::visit(budget, items, |budget, entry| {
            let position = if index.is_empty() {
                entries.iter().position(|old| old.key == entry.key)
            } else {
                index.get(&IndexKey(entry.key)).copied()
            };
            if let Some(slot) = position {
                entries[slot] = entry;
            } else {
                if entries.len() == ASSOCIATION_INDEX_THRESHOLD {
                    for (i, old) in entries.iter().enumerate() {
                        budget.entry(&mut index)?;
                        index.insert(IndexKey(old.key), i);
                    }
                }
                if !index.is_empty() {
                    budget.entry(&mut index)?;
                    index.insert(IndexKey(entry.key), entries.len());
                }
                budget.push(&mut entries, entry)?;
            }
            Ok(())
        })?;
        Ok(valid.then_some(entries))
    }
}

// Hashing Expr directly would recurse through a compound key (including
// every copy in a shared tree). Index by a bounded structural prefix and
// use full Expr equality to disambiguate collisions.
#[derive(PartialEq, Eq)]
struct IndexKey<'a>(&'a Expr);

impl std::hash::Hash for IndexKey<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        const PREFIX: usize = 16;
        let mut pending: [&[Expr]; PREFIX] = [&[]; PREFIX];
        let mut used = 0;
        let mut next = self.0;
        for _ in 0..PREFIX {
            match next {
                Expr::Atom(atom) => atom.hash(state),
                Expr::Call { head, args } => {
                    args.len().hash(state);
                    if !args.is_empty() {
                        pending[used] = args;
                        used += 1;
                    }
                    next = head;
                    continue;
                }
            }
            if used == 0 {
                break;
            }
            let Some((first, rest)) = pending[used - 1].split_first() else {
                break;
            };
            next = first;
            if rest.is_empty() {
                used -= 1;
            } else {
                pending[used - 1] = rest;
            }
        }
    }
}

// Most evaluated owners are already flat and distinct. Check this without
// collecting the entries or cloning the keys. A duplicate or bundle still
// goes through the normal write-view canonicalizer below.
fn flat_distinct(budget: &mut Budget<'_>, args: &[Expr]) -> Result<bool, EvalError> {
    let mut keys = budget.key_set(args.len())?;
    for (i, rule) in args.iter().enumerate() {
        if i % POLL_STRIDE == POLL_STRIDE - 1 {
            budget.poll()?;
        }
        let Some((key, _)) = flat_association_rule_parts(rule) else {
            return Ok(false);
        };
        if !keys.insert(IndexKey(key)) {
            return Ok(false);
        }
    }
    Ok(true)
}

// SubsetMap validates paths and empty branches before generating any
// canonical slots. Borrow the write order without rebuilding it here.
impl<'a> SubsetOrder<'a> {
    pub(in crate::runtime) fn read(
        budget: &mut Budget<'_>,
        args: &'a [Expr],
    ) -> Result<Option<Self>, EvalError> {
        let items = match args {
            [Expr::Call { head, args }]
                if is_system_symbol_name(head, "Association")
                    || is_system_symbol_name(head, heads::structure::LIST) =>
            {
                args.as_slice()
            }
            _ => args,
        };
        if items.len() > ASSOCIATION_INDEX_THRESHOLD && flat_distinct(budget, items)? {
            return Ok(Some(Self::Flat(items)));
        }
        let Some(entries) = Entry::entries(budget, items)? else {
            return Ok(None);
        };
        if items.len() <= ASSOCIATION_INDEX_THRESHOLD
            && items.len() == entries.len()
            && entries
                .iter()
                .zip(items)
                .all(|(e, item)| std::ptr::eq(e.rule, item))
        {
            return Ok(Some(Self::Flat(items)));
        }
        let mut order = Vec::new();
        budget.reserve(&mut order, entries.len())?;
        for (i, entry) in entries.into_iter().enumerate() {
            if i % POLL_STRIDE == POLL_STRIDE - 1 {
                budget.poll()?;
            }
            order.push(entry.rule);
        }
        Ok(Some(Self::Merged(order)))
    }
}

/// The same write view for structural replacements. Reuse flat input storage
/// when possible, including all untouched RuleDelayed expressions.
pub(in crate::runtime) fn canonical_association_rules(
    budget: &mut Budget<'_>,
    args: &SharedArgs,
) -> Result<Option<SharedArgs>, EvalError> {
    if args.len() > ASSOCIATION_INDEX_THRESHOLD && flat_distinct(budget, args)? {
        return Ok(Some(args.clone()));
    }
    let Some(entries) = Entry::entries(budget, args)? else {
        return Ok(None);
    };
    if entries.len() == args.len()
        && entries
            .iter()
            .zip(args.iter())
            .all(|(entry, item)| std::ptr::eq(entry.rule, item))
    {
        return Ok(Some(args.clone()));
    }

    let mut rules = budget.arguments(entries.len())?;
    for entry in entries {
        rules.push(budget.copy(entry.rule)?);
    }
    Ok(Some(SharedArgs::new(rules)))
}
