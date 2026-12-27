//! Match the source snapshot's owner set, including empty definition
//! reservations and declared exports. A name mentioned only in a value,
//! stub or Default argument does not bring along standalone metadata.
//! Check private ownership even for omitted live mutations. Only static
//! private attributes derived from the registration survive.

use super::super::{
    Deadline, Expr,
    budget::ALLOCATION,
    symbols::{Key, key},
    units::Captured,
    values::{self, Nodes},
    wire::{MAX_ROWS, Writer},
};
use super::{Index, Phase, Result, Session, Symbol, mask};
use crate::runtime::{MessageDefinition, MessageNameKey};
use std::collections::BTreeSet;

pub(in crate::runtime::session::binary_snapshot) struct Metadata<'a> {
    source: &'a Session,
    owners: Vec<(&'a Symbol, usize)>,
}

#[inline]
fn messages(s: &Session, symbol: Symbol) -> impl Iterator<Item = (&str, &MessageDefinition)> {
    // Both the map and the wire sort by (owner, tag).
    let start = MessageNameKey {
        symbol,
        tag: String::new(),
    };
    s.message_definitions
        .range(start..)
        .take_while(move |(k, _)| k.symbol == symbol)
        .map(|(k, v)| (k.tag.as_str(), v))
}

pub(in crate::runtime::session::binary_snapshot) fn capture<'a, const VERSION: u16>(
    source: &'a Session,
    units: &Captured<'_>,
    nodes: &mut Nodes,
    keys: &mut BTreeSet<Key<'a>>,
    deadline: &Deadline<VERSION>,
) -> Result<Metadata<'a>> {
    // Registration materializes nonempty catalog attributes. Options,
    // syntax and catalog templates are fallbacks, never stored overrides.
    for (symbol, spec) in &source.builtins {
        deadline.poll(Phase::Capture)?;
        if !spec.attributes.is_empty() && source.attributes.get(symbol) != Some(&spec.attributes) {
            return Err("modified installed metadata");
        }
    }
    let mut owners = Vec::new();
    let mut consider = |s: &'a Symbol| -> Result<()> {
        deadline.poll(Phase::Capture)?;
        if s.is_system() {
            return Err("modified installed metadata");
        }
        if !units.private_owner(s)?
            && (source.definitions.contains_key(s) || units.exports.contains(s))
        {
            // Each of the four stores contributes at most one entry per
            // owner before the sorted merge.
            if owners.len() == 4 * MAX_ROWS {
                return Err("too many rows");
            }
            owners.try_reserve(1).map_err(|_| ALLOCATION)?;
            owners.push((s, 0usize));
        }
        Ok(())
    };
    for (s, attrs) in &source.attributes {
        if s.is_system()
            && !attrs.is_empty()
            && source
                .builtins
                .get(s)
                .is_some_and(|spec| spec.attributes == *attrs)
        {
            continue;
        }
        consider(s)?;
    }
    for s in source
        .options
        .keys()
        .chain(source.syntax_information.keys())
    {
        consider(s)?;
    }
    let mut previous = None;
    for name in source.message_definitions.keys() {
        deadline.poll(Phase::Capture)?;
        if previous != Some(name.symbol) {
            consider(&name.symbol)?;
            previous = Some(name.symbol);
        }
    }
    owners.sort_unstable_by_key(|&(s, _)| *s);
    owners.dedup();
    if owners.len() > MAX_ROWS {
        return Err("too many rows");
    }
    for &mut (s, ref mut count) in &mut owners {
        deadline.poll(Phase::Capture)?;
        if source
            .attributes
            .get(s)
            .is_some_and(|attrs| attrs.is_empty())
        {
            return Err("empty stored attributes");
        }
        if let Some(options) = source.options.get(s) {
            if options.is_empty() {
                return Err("empty stored options");
            }
            for (name, value, _) in options.iter() {
                keys.insert(key(name));
                if keys.len() > MAX_ROWS {
                    return Err("too many symbols");
                }
                nodes.collect(value, keys, deadline)?;
            }
        }
        if let Some(value) = source.syntax_information.get(s) {
            nodes.collect(value, keys, deadline)?;
        }
        for (_, template) in messages(source, *s) {
            deadline.poll(Phase::Capture)?;
            if template.immediate.is_none() && template.delayed.is_none() {
                return Err("missing message template");
            }
            *count += 1;
            for value in template.immediate.iter().chain(&template.delayed) {
                nodes.collect(value, keys, deadline)?;
            }
        }
    }
    Ok(Metadata { source, owners })
}

impl Metadata<'_> {
    #[inline]
    pub(in crate::runtime::session::binary_snapshot) fn mark(
        &self,
        index: &Index<'_>,
        owners: &mut [bool],
    ) -> Result<()> {
        for &(s, _) in &self.owners {
            owners[index.index(key(s))?] = true;
        }
        Ok(())
    }

    pub(in crate::runtime::session::binary_snapshot) fn write<const VERSION: u16>(
        &self,
        index: &Index<'_>,
        out: &mut Writer<'_, VERSION>,
    ) -> Result<()> {
        let optional = |out: &mut Writer<'_, VERSION>, value: Option<&Expr>| {
            out.byte(u8::from(value.is_some()))?;
            if let Some(expr) = value {
                values::write(expr, index, out)?;
            }
            Ok(())
        };
        out.section(self.owners.len(), |out| {
            for &(s, count) in &self.owners {
                out.index(index.index(key(s))?)?;
                out.mask(mask(
                    self.source.attributes.get(s).copied().unwrap_or_default(),
                ))?;
                let options = self.source.options.get(s);
                out.index(options.map_or(0, |o| o.len()))?;
                if let Some(options) = options {
                    for (name, value, delayed) in options.iter() {
                        out.index(index.index(key(name))?)?;
                        out.byte(u8::from(delayed))?;
                        values::write(value, index, out)?;
                    }
                }
                optional(out, self.source.syntax_information.get(s))?;
                out.index(count)?;
                for (tag, template) in messages(self.source, *s) {
                    out.text(tag)?;
                    out.byte(u8::from(template.immediate.is_some()))?;
                    out.byte(u8::from(template.delayed.is_some()))?;
                    for value in template.immediate.iter().chain(&template.delayed) {
                        values::write(value, index, out)?;
                    }
                }
            }
            Ok(())
        })
    }
}
